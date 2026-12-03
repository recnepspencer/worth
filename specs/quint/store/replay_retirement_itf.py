"""Replay the Directory court's projected file observations against Quint."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

MODEL = Path(__file__).with_name("inline_generation_retirement.qnt")
CUTS = {
    "intent-durable": ([], ["removeFile(2)", "syncRemoval(2)"]),
    "unlink-volatile": (["removeFile(2)"], ["removeFile(2)", "syncRemoval(2)"]),
    "unlink-durable": (["removeFile(2)", "syncRemoval(2)"], []),
}


def validate(trace, path):
    states = trace["states"]
    if trace["vars"] != ["stage", "visible"] or len(states) != 5:
        raise ValueError(f"Unexpected trace schema in {path}")
    stages = [state["stage"] for state in states]
    if stages[:2] != ["published", "repacked"] or stages[-2:] != ["reopened", "settled"]:
        raise ValueError(f"Unexpected retirement stages in {path}")
    if stages[2] not in CUTS or any(type(state["visible"]) is not bool for state in states):
        raise ValueError(f"Invalid retirement observation in {path}")
    return states


def replay(states, index):
    before_cut, after_reopen = CUTS[states[2]["stage"]]
    transitions = [
        [],
        ["repack(2)"],
        ["beginReclaim(2, 64)", *before_cut],
        ["coldReopen"],
        [*after_reopen, "completeReclaim(2)"],
    ]
    lines = [f"  run directoryTrace{index}Test = init"]
    for state, actions in zip(states, transitions, strict=True):
        lines.extend(f"    .then({action})" for action in actions)
        visible = str(state["visible"]).lower()
        lines.append(f"    .expect(s.disk.exclude(s.volatileUnlinks).contains(2) == {visible})")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("traces", type=Path)
    parser.add_argument("--quint", default="quint")
    args = parser.parse_args()
    paths = sorted(args.traces.glob("retirement_*.itf.json"))
    if len(paths) < 256:
        parser.error("expected at least 256 Directory traces")
    with tempfile.TemporaryDirectory(prefix="store-retirement-itf-") as temporary:
        directory = Path(temporary)
        shutil.copyfile(MODEL, directory / MODEL.name)
        suite = directory / "directory_replay.qnt"
        tests = [replay(validate(json.loads(path.read_text()), path), index)
                 for index, path in enumerate(paths)]
        suite.write_text('module directory_replay {\n'
                         '  import inline_generation_retirement.* from "./inline_generation_retirement"\n'
                         + "\n".join(tests) + "\n}\n")
        subprocess.run([args.quint, "test", str(suite), "--max-samples=1"], check=True)


if __name__ == "__main__":
    main()
