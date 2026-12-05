"""Replay the Store mixed-transition court at each cold Directory crash cut.

Run the transition_signal_effect courts with WORTH_SIGNAL_TRANSITION_ITF_DIR
or WORTH_SIGNAL_PROGRAMME_ITF_DIR set to an output directory and pass that
directory to this script.
"""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

MODEL = Path(__file__).with_name("signal_branch_overlay.qnt")
EFFECTS = ("publishNative", "publishSignal", "selectWorld")
CUTS = ("plan", "native", "signal")


def read_cut(path):
    trace = json.loads(path.read_text())
    cold, finished = trace["states"]
    programme = {"topology", "occurrencePreserved", "stagingRefused"}
    required = {"native", "signal", "world"}
    for state in (cold, finished):
        if (
            set(state) not in (required, required | programme)
            or any(type(state[key]) is not bool for key in programme & set(state))
            or type(state["native"]) is not bool
            or any(type(state[k]) is not int or state[k] < 0 for k in ("signal", "world"))
        ):
            raise ValueError(f"Invalid owner observations in {path}")
    return cold, finished


def expect(state):
    native = str(state["native"]).lower()
    check = (
        f'    .expect(matches({{ native: {native}, signal: {state["signal"]}, '
        f'world: {state["world"]} }}))'
    )
    if "topology" in state:
        check += f'\n    .expect(topologyMatches({str(state["topology"]).lower()}))'
    if "occurrencePreserved" in state:
        preserved = str(state["occurrencePreserved"]).lower()
        check += f"\n    .expect(occurrenceMatches({preserved}))"
    if "stagingRefused" in state:
        refused = str(state["stagingRefused"]).lower()
        check += f"\n    .expect(stagingRefusalMatches({refused}))"
    return check


def test(cut, before, cold, finished):
    lines = [f"  run coldReopenAfter{cut.title()}Test = init", "    .then(recordPlan)"]
    lines.extend(f"    .then({effect})" for effect in EFFECTS[:before])
    lines.extend(("    .then(reopen)", expect(cold)))
    if finished.get("stagingRefused", False):
        lines.extend(("    .then(refuseMismatchedStaging)",
                      expect({**cold, "stagingRefused": True})))
    lines.extend(f"    .then({effect})" for effect in EFFECTS[before:])
    lines.extend(("    .then(reopen)", expect(finished)))
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("traces", type=Path)
    parser.add_argument("--quint", default="quint")
    args = parser.parse_args()
    tests = [test(cut, before, *read_cut(args.traces / f"{cut}.itf.json"))
             for before, cut in enumerate(CUTS)]
    with tempfile.TemporaryDirectory(prefix="mixed-signal-transition-itf-") as temporary:
        directory = Path(temporary)
        shutil.copyfile(MODEL, directory / MODEL.name)
        suite = directory / "mixed_signal_transition_trace.qnt"
        suite.write_text(
            'module mixed_signal_transition_trace {\n'
            '  import mixed_signal_transition(MUTANT = 0).* from "./signal_branch_overlay"\n'
            + "\n\n".join(tests) + "\n}\n"
        )
        subprocess.run([args.quint, "test", str(suite), "--max-samples=1"], check=True)


if __name__ == "__main__":
    main()
