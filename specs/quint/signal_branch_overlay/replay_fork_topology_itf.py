"""Check the physical Store fork and cold readmission trace with Quint."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

MODEL = Path(__file__).with_name("signal_branch_overlay.qnt")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    parser.add_argument("--quint", default="quint")
    args = parser.parse_args()
    initial, actual = json.loads(args.trace.read_text())["states"]
    fields = {
        "parent": int,
        "child": int,
        "copied": bool,
        "copiedNodes": int,
        "recoveredSource": int,
        "sourceMatches": bool,
        "retired": bool,
        "parentPreserved": bool,
    }
    if initial or set(actual) != set(fields):
        raise ValueError("expected the exact Directory fork observation")
    if any(type(actual[name]) is not kind for name, kind in fields.items()):
        raise ValueError("invalid Directory fork observation")
    row = ", ".join(f"{name}: {json.dumps(actual[name])}" for name in fields)
    with tempfile.TemporaryDirectory(prefix="signal-fork-topology-itf-") as directory:
        root = Path(directory)
        shutil.copyfile(MODEL, root / MODEL.name)
        suite = root / "fork_topology.qnt"
        suite.write_text(
            'module fork_topology {\n'
            '  import SignalForkTopologyTrace.* from "./signal_branch_overlay"\n'
            f'  run inheritsOriginalTopologyTest = start.then(replay({{{row}}}))\n'
            '    .expect(RecoveredForkSharesTopology and RecoveredRetirementPreservesParent)\n'
            '}\n'
        )
        subprocess.run([args.quint, "test", str(suite)], cwd=root, check=True)


if __name__ == "__main__":
    main()
