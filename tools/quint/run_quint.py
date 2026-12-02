#!/usr/bin/env python3
"""Check a Quint model, or replay ITF traces of real Rust through one.

Usage:
  python tools/quint/run_quint.py check <Model.qnt> <module> <invariant>
      [--samples N] [--steps N] [--verify N]
  python tools/quint/run_quint.py refute <Model.qnt> <module> <invariant> --verify N
  python tools/quint/run_quint.py trace <Trace.qnt> <trace.itf.json> ...

`check` typechecks the file and simulates `module` against `invariant`. With
`--verify N` Apalache also checks every run of at most N steps.

`refute` is `check` for a mutant: Apalache must find `invariant` violated within N
steps. Anything else, a clean verify or an error, fails.

`trace` needs a module named as its file is, with an action `start`, a `State` record
type, an action `replay(s: State)` and a predicate `matches(s: State)`. Each state of an ITF
trace after its first is replayed in turn and must match. A trace no run of the model
explains fails.

Locates `quint` in PATH or QUINT. Apalache needs a JRE, found through JAVA_HOME.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile


def binary() -> str:
    found = os.environ.get("QUINT") or shutil.which("quint")
    if not found:
        raise SystemExit("ERROR: quint not found. Install it, or set QUINT to its path.")
    return found


def quint(*args: str) -> int:
    print("Running: quint", " ".join(args), flush=True)
    return subprocess.run([binary(), *args]).returncode


def literal(value: object) -> str:
    """One ITF value as a Quint expression."""
    if isinstance(value, bool):
        return str(value).lower()
    if isinstance(value, (int, str)):
        return json.dumps(value)
    if isinstance(value, list):
        return "[" + ", ".join(map(literal, value)) + "]"
    if not isinstance(value, dict):
        raise SystemExit(f"ERROR: not an ITF value: {value!r}")
    if "#bigint" in value:
        return str(int(value["#bigint"]))
    if "#set" in value:
        return "Set(" + ", ".join(map(literal, value["#set"])) + ")"
    if "#map" in value:
        return "Map(" + ", ".join(f"{literal(k)} -> {literal(v)}" for k, v in value["#map"]) + ")"
    if "#tup" in value:
        return "(" + ", ".join(map(literal, value["#tup"])) + ")"
    return "{ " + ", ".join(f"{k}: {literal(v)}" for k, v in value.items()) + " }"


def check(options: argparse.Namespace) -> int:
    spec = str(options.spec)
    if quint("typecheck", spec):
        return 1
    run = ["run", spec, f"--main={options.module}", f"--invariant={options.invariant}"]
    if quint(*run, f"--max-samples={options.samples}", f"--max-steps={options.steps}"):
        return 1
    if options.verify is None:
        return 0
    return quint(
        "verify", spec, f"--main={options.module}", f"--invariant={options.invariant}",
        f"--max-steps={options.verify}",
    )


def refute(options: argparse.Namespace) -> int:
    spec = str(options.spec)
    if quint("typecheck", spec):
        return 1
    args = ["verify", spec, f"--main={options.module}", f"--invariant={options.invariant}",
            f"--max-steps={options.verify}"]
    print("Running: quint", " ".join(args), flush=True)
    run = subprocess.run([binary(), *args], capture_output=True, text=True)
    output = run.stdout + run.stderr
    print(output, end="", flush=True)
    if run.returncode != 0 and "[violation]" in output:
        print(f"REFUTED: {options.module} violates {options.invariant}", flush=True)
        return 0
    print(f"ERROR: {options.module} was expected to violate {options.invariant}", flush=True)
    return 1


def replay(spec: pathlib.Path, traces: list[pathlib.Path], trace_module: str) -> int:
    runs = []
    for index, path in enumerate(traces):
        states = json.loads(path.read_text(encoding="utf-8"))["states"][1:]
        if not states:
            raise SystemExit(f"ERROR: {path} has no step")
        steps = "".join(
            f"\n    .then(replay({state})).expect(matches({state}))"
            for state in (literal({k: v for k, v in one.items() if k != "#meta"}) for one in states)
        )
        runs.append(f"  // {path.name}\n  run trace{index}Test = start{steps}\n")
    with tempfile.TemporaryDirectory(prefix="quint-trace-") as tmp:
        # Every model directory beside the spec's, so an import of another owner's
        # model (`../<owner>/<Model>`) resolves as it does in the tree.
        root = pathlib.Path(tmp) / spec.parent.parent.name
        shutil.copytree(spec.parent.parent, root, ignore=shutil.ignore_patterns("*.json"))
        module = root / spec.parent.name / "Replay.qnt"
        module.write_text(
            f'module Replay {{\n  import {trace_module}.* from "./{spec.stem}"\n\n'
            + "\n".join(runs) + "}\n",
            encoding="utf-8",
        )
        # The Rust evaluator stops on a run of a few dozen chained steps; a replay
        # is one deterministic sample, which the TypeScript evaluator takes whole.
        return quint("test", str(module), "--main=Replay", "--max-samples=1", "--backend=typescript")


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    modes = parser.add_subparsers(dest="mode", required=True)
    checking = modes.add_parser("check")
    checking.add_argument("spec", type=pathlib.Path)
    checking.add_argument("module")
    checking.add_argument("invariant")
    checking.add_argument("--samples", type=int, default=10_000)
    checking.add_argument("--steps", type=int, default=16)
    checking.add_argument("--verify", type=int)
    refuting = modes.add_parser("refute")
    refuting.add_argument("spec", type=pathlib.Path)
    refuting.add_argument("module")
    refuting.add_argument("invariant")
    refuting.add_argument("--verify", type=int, required=True)
    tracing = modes.add_parser("trace")
    tracing.add_argument("spec", type=pathlib.Path)
    tracing.add_argument("traces", type=pathlib.Path, nargs="+")
    tracing.add_argument("--module", help="Trace module name (defaults to the spec file stem)")
    options = parser.parse_args(argv[1:])
    if options.mode == "check":
        return check(options)
    if options.mode == "refute":
        return refute(options)
    return replay(options.spec.resolve(), options.traces, options.module or options.spec.stem)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
