#!/usr/bin/env python3
"""Replay the seeded Memory and Directory MergeSession courts through Quint.

Run nextest's determinism::review_resolution courts with
WORTH_DST_TRACE_DIR set to a fresh directory. Pass that directory here.
For a nightly run, set WORTH_DST_SEEDS=10000 and pass --seeds 10000 here.
"""

import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile

MODEL = Path(__file__).resolve().with_name("merge_session_graph_conflicts_trace.qnt")
RUNNER = MODEL.parents[3] / "tools/quint/run_quint.py"
BATCH_SIZE = 32


def replay(paths, *, capture_output=False):
    return subprocess.run(
        [sys.executable, str(RUNNER), "trace", str(MODEL), *map(str, paths)],
        text=True, capture_output=capture_output,
    )


def rejected_mutations(paths):
    mutations = {
        "AcyclicityViolation": "Sealed",
        "OwnedParentMissing": "Sealed",
        "DistinctApproverRequired": "Settled",
        "StaleReview": "Settled",
    }
    for path in paths:
        trace = json.loads(path.read_text())
        for i, row in enumerate(trace["states"]):
            refusal = row["reply"]
            if refusal not in mutations:
                continue
            # Preserve the real request and prior observations. For approval,
            # borrow the successful reply and publication from this same run.
            reply = mutations.pop(refusal)
            if reply == "Settled":
                settled = trace["states"][-1]
                assert settled["reply"] == reply
                row["head_moved"] = settled["head_moved"]
                row["images"] = settled["images"]
            row["reply"] = reply
            trace["states"] = trace["states"][:i + 1]
            yield refusal, trace
            break
        if not mutations:
            return
    if mutations:
        raise SystemExit(f"Missing Rust refusal observations: {', '.join(mutations)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--seeds", type=int, default=256)
    args = parser.parse_args()
    if args.seeds < 256:
        parser.error("the replay requires at least 256 seeds per medium")

    paths = [
        args.directory / f"merge-session-{medium}-{seed}.itf.json"
        for medium in ("memory", "directory")
        for seed in range(args.seeds)
    ]
    for path in paths:
        if not path.is_file():
            parser.error(f"missing Rust trace {path}")
    for start in range(0, len(paths), BATCH_SIZE):
        replay(paths[start:start + BATCH_SIZE]).check_returncode()

    rejections = 0
    with tempfile.TemporaryDirectory(prefix="merge-session-negative-") as temp:
        for refusal, trace in rejected_mutations(paths):
            path = Path(temp) / f"missed-{refusal}.itf.json"
            path.write_text(json.dumps(trace))
            result = replay([path], capture_output=True)
            output = result.stdout + result.stderr
            if result.returncode == 0 or "trace0Test" not in output or "1 failed" not in output:
                raise SystemExit(f"Expected a failing replay for {refusal}\n{output}")
            print(f"REJECTED: {refusal} reported as success")
            rejections += 1
    print(f"Replayed {len(paths)} Rust traces ({args.seeds} per medium); rejected {rejections} mutations")


if __name__ == "__main__":
    main()
