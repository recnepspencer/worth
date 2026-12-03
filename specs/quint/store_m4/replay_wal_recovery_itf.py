#!/usr/bin/env python3
"""Replay observed Rust checkpoint and WAL closeout states in Quint."""
import argparse
import json
import pathlib
import subprocess
import tempfile


MODEL = pathlib.Path(__file__).with_name("wal_recovery_settlement.qnt")


def state_assertion(state):
    def literal(value):
        if isinstance(value, bool):
            return str(value).lower()
        return str(int(value["#bigint"]))

    return " and ".join(f"{name} == {literal(value)}" for name, value in state.items())


def stream_trace(states):
    start, opened, *middle, faulted = states
    actions = [
        f"init.expect({state_assertion(start)})",
        f"openStream.expect({state_assertion(opened)})",
    ]
    actions += [f"streamEffect(Success).expect({state_assertion(state)})" for state in middle]
    actions += [f"streamEffect(Indeterminate).expect({state_assertion(faulted)})"]
    return ".then(".join(actions) + ")" * (len(actions) - 1)


def wal_trace(states):
    crash, settled = states
    count = int(crash["durable"]["#bigint"])
    actions = ["init", *(["wal"] * count), f"crash.expect({state_assertion(crash)})"]
    actions += ["nextMember"] * count + [f"publish.expect({state_assertion(settled)})"]
    return ".then(".join(actions) + ")" * (len(actions) - 1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=pathlib.Path)
    parser.add_argument("--quint", nargs="+", default=["quint"])
    args = parser.parse_args()
    tests = []
    for kind, replay in (("stream", stream_trace), ("wal", wal_trace)):
        paths = sorted(args.directory.glob(f"{kind}-*.itf.json"))
        if len(paths) < 256:
            raise SystemExit(f"{kind}: expected at least 256 Rust traces, got {len(paths)}")
        for trace in paths:
            seed = int(trace.name.split(".")[0].split("-")[1])
            states = json.loads(trace.read_text())["states"]
            tests.append(f"  run {kind}{seed}Test = {replay(states)}\n")
    with tempfile.TemporaryDirectory() as directory:
        model = pathlib.Path(directory, MODEL.name)
        model.write_text(MODEL.read_text())
        replay = pathlib.Path(directory, "replay.qnt")
        replay.write_text(
            f'module replay {{\n  import wal_recovery_settlement.* from "./{MODEL.stem}"\n'
            + "".join(tests)
            + "}\n"
        )
        subprocess.run(
            [*args.quint, "test", str(replay), "--max-samples=1", "--verbosity=1"],
            check=True,
        )


if __name__ == "__main__":
    main()
