"""Latest-job checks in the async obligation track, including a negative replay."""
import json
import pathlib
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/quint"))
import run_batch

MODEL = "proofs/quint/AsyncAndTemporalLifecycle.qnt"
TRACE = "proofs/quint/conformance/latest_job.itf.json"
PROPERTY = "latest_answer_matches_current_key"


def calls():
    replay = ["trace", MODEL, TRACE, "--module", "LatestReplay"]
    bounds = ["--samples", "20000", "--steps", "12", "--verify", "6"]
    return [
        ["check", MODEL, "LatestTrace", PROPERTY, *bounds],
        ["witness", MODEL, "LatestTrace", "witnessABA", *bounds],
        ["refute", MODEL, "MatchByKey", PROPERTY, "--verify", "4"],
        replay,
    ]


def main():
    batch = calls()
    replay = batch[-1]
    results = list(run_batch.outcomes(batch, 4))
    for result in results:
        print(result.output)
    if not all(r.passed for r in results):
        return 1
    with tempfile.TemporaryDirectory() as scratch:
        trace = pathlib.Path(scratch) / "tampered.itf.json"
        data = json.loads((ROOT / TRACE).read_text())
        data["states"][-1]["trace"]["answer"]["#bigint"] = "0"
        trace.write_text(json.dumps(data))
        replay[2] = str(trace)
        negative = next(run_batch.outcomes([replay], 1))
        if negative.passed or "Tests failed" not in negative.output:
            print(negative.output)
            return 1
        print("Rejected tampered latest_job.itf.json answer")
    return 0


if __name__ == "__main__":
    sys.exit(main())
