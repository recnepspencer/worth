"""Replay the Rust Host's seeded branch-edit traces in Quint."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile


MODEL = Path(__file__).with_name("signal_branch_overlay.qnt")
ANSWER = {
    "branch": int, "target": int, "watched": int, "recomputed": int,
    "shared": int, "closed": bool,
}
EDIT = {"branch": int, "leaf": int, "value": int}


def checked_record(value, fields):
    if type(value) is not dict or set(value) != set(fields):
        raise ValueError(f"expected fields {tuple(fields)}, got {value!r}")
    if any(type(value[name]) is not kind for name, kind in fields.items()):
        raise ValueError(f"invalid field type in {value!r}")
    return value


def literal(record):
    return "{ " + ", ".join(f"{key}: {json.dumps(value)}" for key, value in record.items()) + " }"


def tests(row, seed):
    checked_record(row, {"seed": int, "edits": list, "reopen_after": int,
                         "memory": dict, "directory": dict})
    if row["seed"] != seed or len(row["edits"]) != 9 or not 0 < row["reopen_after"] < 9:
        raise ValueError(f"invalid schedule for seed {seed}")
    for medium in ("memory", "directory"):
        observed = checked_record(row[medium], {"copied": int, "answers": list, "reclaimed": bool})
        if len(observed["answers"]) != 3:
            raise ValueError(f"expected three branch answers for seed {seed} on {medium}")
        lines = [f"  run {medium}Seed{seed}Test = start"]
        lines.extend(f"    .then(fork({branch}))" for branch in range(3))
        for event, edit in enumerate(row["edits"], 1):
            checked_record(edit, EDIT)
            lines.append(f"    .then(edit({edit['branch']}, {edit['leaf']}, {edit['value']}))")
            if medium == "directory" and event == row["reopen_after"]:
                lines.append("    .then(reopen)")
        for branch, answer in enumerate(observed["answers"]):
            lines.append(f"    .expect(matches({branch}, {literal(checked_record(answer, ANSWER))}))")
            lines.append(f"    .then(retire({branch}))")
        lines.append(f"    .expect(clean({observed['copied']}, {str(observed['reclaimed']).lower()}))")
        yield "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    parser.add_argument("--quint", default="quint")
    args = parser.parse_args()
    states = json.loads(args.trace.read_text())["states"]
    if len(states) < 256:
        raise ValueError("the court must emit at least 256 complete paired schedules")
    with tempfile.TemporaryDirectory(prefix="signal-seeded-host-itf-") as tmp:
        root = Path(tmp)
        shutil.copyfile(MODEL, root / MODEL.name)
        suite = root / "seeded_host.qnt"
        # Bound generated module size for nightly traces.
        for start in range(0, len(states), 16):
            cases = [
                test
                for seed, row in enumerate(states[start:start + 16], start)
                for test in tests(row, seed)
            ]
            suite.write_text(
                'module seeded_host {\n'
                '  import SignalSeededHostTrace.* from "./signal_branch_overlay"\n'
                + "\n".join(cases) + "\n}\n"
            )
            subprocess.run(
                [args.quint, "test", str(suite), "--max-samples=1", "--backend=typescript", "--verbosity=1"],
                cwd=root,
                check=True,
            )
    print(f"Replayed {2 * len(states)} Rust Host schedules in Quint.")


if __name__ == "__main__":
    main()
