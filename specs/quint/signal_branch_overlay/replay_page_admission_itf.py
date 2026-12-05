"""Replay independent cold Directory page observations against Quint.

Run the cold_overlay_pages_require_the_exact_branch_head_schema_scope_and_checksum
court with WORTH_SIGNAL_OVERLAY_ITF set to the output path, then pass that path
to this script.
"""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

MODEL = Path(__file__).with_name("signal_branch_overlay.qnt")
AXES = ("branch", "commit", "schema", "scope", "checksum")


def replay(states):
    if not states or states[0] != {}:
        raise ValueError("expected the initial Directory court state")
    observed = set()
    lines = ["  run directoryPageAdmissionTest = start"]
    for state in states[1:]:
        if set(state) != {*AXES, "hit"} or type(state["hit"]) is not bool:
            raise ValueError("invalid Directory page observation")
        coordinates = tuple(state[axis] for axis in AXES)
        if any(type(value) is not int or value not in (0, 1) for value in coordinates):
            raise ValueError("invalid Directory page coordinate")
        if coordinates in observed:
            raise ValueError("duplicate Directory page observation")
        observed.add(coordinates)
        fields = [f"{axis}: {state[axis]}" for axis in AXES]
        fields.append(f"hit: {str(state['hit']).lower()}")
        record = "{ " + ", ".join(fields) + " }"
        lines.extend((f"    .then(replay({record}))", f"    .expect(matches({record}))"))
    expected = {(0,) * len(AXES)}
    expected.update(tuple(int(axis == index) for axis in range(len(AXES)))
                    for index in range(len(AXES)))
    if observed != expected:
        raise ValueError("expected the exact page and an independent mismatch for each axis")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    parser.add_argument("--quint", default="quint")
    args = parser.parse_args()
    test = replay(json.loads(args.trace.read_text())["states"])
    with tempfile.TemporaryDirectory(prefix="signal-page-admission-itf-") as temporary:
        directory = Path(temporary)
        shutil.copyfile(MODEL, directory / MODEL.name)
        suite = directory / "directory_page_admission.qnt"
        suite.write_text(
            'module directory_page_admission {\n'
            '  import SignalOverlayPageAdmissionTrace.* from "./signal_branch_overlay"\n'
            + test + "\n}\n"
        )
        subprocess.run([args.quint, "test", str(suite), "--max-samples=1"], check=True)


if __name__ == "__main__":
    main()
