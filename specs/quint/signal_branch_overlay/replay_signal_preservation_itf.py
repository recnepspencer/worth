"""Replay the actual Query Host preservation courts across cold Directory reopen.

Set WORTH_SIGNAL_PRESERVATION_ITF_DIR when running the checkpoint_transition
courts and pass that directory to this script.
"""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

MODEL = Path(__file__).with_name("signal_branch_overlay.qnt")


def read_observation(path):
    (state,) = json.loads(path.read_text())["states"]
    if (
        set(state) != {"world", "signal", "retainedDefinition"}
        or type(state["retainedDefinition"]) is not bool
        or any(type(state[key]) is not int or state[key] < 0 for key in ("signal", "world"))
    ):
        raise ValueError(f"Invalid cold Home observation in {path}")
    return state


def replay(case, admitted, state):
    retained = str(state["retainedDefinition"]).lower()
    return (
        f"  run {case}ReopenTest = start({admitted})\n"
        "    .then(transition).then(reopen)\n"
        f'    .expect(matches({{ world: {state["world"]}, signal: {state["signal"]}, '
        f"retainedDefinition: {retained} }}))"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("traces", type=Path)
    parser.add_argument("--quint", default="quint")
    args = parser.parse_args()
    tests = [
        replay(case, admitted, read_observation(args.traces / f"{case}.itf.json"))
        for case, admitted in (("compatible", "true"), ("incompatible", "false"))
    ]
    with tempfile.TemporaryDirectory(prefix="signal-preservation-itf-") as temporary:
        directory = Path(temporary)
        shutil.copyfile(MODEL, directory / MODEL.name)
        suite = directory / "signal_preservation_trace.qnt"
        suite.write_text(
            'module signal_preservation_trace {\n'
            '  import preserved_signal_home(MUTANT = 0).* from "./signal_branch_overlay"\n'
            + "\n".join(tests) + "\n}\n"
        )
        subprocess.run([args.quint, "test", str(suite), "--max-samples=1"], check=True)


if __name__ == "__main__":
    main()
