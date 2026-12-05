"""Check the real Host comparison trace against its Directory parity model."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    parser.add_argument("--quint", default="quint")
    args = parser.parse_args()
    initial, actual = json.loads(args.trace.read_text())["states"]
    fields = {
        "recomputed": int, "shared": int, "memoryValue": int, "directoryValue": int,
        "watchValue": int, "coldComputes": int, "denied": bool, "closed": bool, "reclaimed": bool,
    }
    if initial or set(actual) != set(fields):
        raise ValueError("expected an exact Host parity observation")
    if any(type(actual[name]) is not kind for name, kind in fields.items()):
        raise ValueError("invalid Host parity observation")
    row = ", ".join(f"{name}: {json.dumps(actual[name])}" for name in fields)
    model = Path(__file__).with_name("signal_branch_overlay.qnt")
    with tempfile.TemporaryDirectory(prefix="signal-host-parity-itf-") as directory:
        root = Path(directory)
        shutil.copyfile(model, root / model.name)
        suite = root / "host_parity.qnt"
        suite.write_text(
            'module host_parity {\n'
            '  import SignalHostParityTrace.* from "./signal_branch_overlay"\n'
            f'  run coldParityTest = start.then(replay({{{row}}})).expect(ColdParity)\n'
            '}\n'
        )
        subprocess.run([args.quint, "test", str(suite)], cwd=root, check=True)


if __name__ == "__main__":
    main()
