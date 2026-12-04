#!/usr/bin/env python3
"""Check the proved Lean model against the Store court's ITF observations."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def big(value):
    return int(value["#bigint"])


def replay(traces):
    source = Path(__file__).resolve().parent / "GroupCommitBounds.lean"
    lean = Path.home() / ".elan" / "bin" / "lean"
    with tempfile.TemporaryDirectory(prefix="group-commit-lean-") as directory:
        build = Path(directory)
        subprocess.run(
            [str(lean), "--root=" + str(source.parent), "-o", str(build / "GroupCommitBounds.olean"),
             str(source)],
            check=True,
        )
        validations = ["import GroupCommitBounds", "open GroupCommitBounds"]
        for trace in traces:
            states = json.loads(trace.read_text())["states"][1:]
            terminal = states[-1]
            assert terminal["event"] == "settled", trace
            arrivals = [big(state["id"]) for state in states[:-1] if state["event"] == "queued"]
            winners = [big(member) for member in terminal["winners"]]
            validations.append(
                f"example : courtObservation {arrivals} = "
                f"({json.dumps(terminal['answers'])}, {big(terminal['fullSyncs'])}, {winners})"
                f" := by decide -- {trace.name}"
            )
        test = build / "Replay.lean"
        test.write_text("\n".join(validations) + "\n")
        subprocess.run([str(lean), str(test)], check=True, env=dict(os.environ, LEAN_PATH=directory))
    print(f"Lean matched {len(traces)} Rust runtime observations.")


if __name__ == "__main__":
    traces = sorted(Path(sys.argv[1]).glob("*.itf.json"))
    if not traces:
        raise SystemExit("No runtime observations found")
    replay(traces)
