#!/usr/bin/env python3
"""Check a Quint model, witness its scenarios, or replay ITF traces of real Rust.

Usage:
  python tools/quint/run_quint.py check <Model.qnt> <module> <invariant>
      [--samples N] [--steps N] [--verify N] [--invariants-after]
  python tools/quint/run_quint.py refute <Model.qnt> <module> <invariant> --verify N
      [--invariants-after]
  python tools/quint/run_quint.py witness <Model.qnt> <module> <scenario>
      [--samples N] [--steps N] [--verify N]
  python tools/quint/run_quint.py trace <Trace.qnt> <trace.itf.json> ...

`check` typechecks the file and simulates `module` against `invariant`. With
`--verify N` Apalache also checks every run of at most N steps.

`refute` is `check` for a mutant: Apalache must find `invariant` violated within N
steps. Anything else, a clean verify or an error, fails.

`--invariants-after` (check and refute) has Apalache check the invariant once per
step over every transition taken together (`search.invariant.mode=after`), rather
than after each transition apart: the same states up to the same bound, in far
fewer solver calls when many transitions are enabled.

`witness` proves a scenario is reachable on the unmutated model, so an invariant
that holds is not holding vacuously. `scenario` is a state predicate of `module`
(a definition name, idiomatically `val witness<Name>`, or an expression), passed to
Quint's native `--observation`: the run stops at the first state satisfying it and
fails when none is reached. Simulation (`quint run`, N samples of M steps) must
observe it; with `--verify N` Apalache must also find a run of at most N steps that
reaches it (`--samples 0 --verify N` leaves a scenario too deep for random simulation
to Apalache alone). Never reaching the scenario exits non-zero with `NOT WITNESSED`.

`trace` needs a module named as its file is, with an action `start`, a `State` record
type, an action `replay(s: State)` and a predicate `matches(s: State)`. Each state of an ITF
trace after its first is replayed in turn and must match. A trace no run of the model
explains fails.

Every run is isolated, so independent runs may execute concurrently: Quint and
Apalache run from a fresh scratch directory (Apalache's `_apalache-out` never
lands in the tree or in another run's output), and each `quint verify` spawns
its own Apalache server on a port reserved for it.

Locates `quint` in PATH or QUINT. Apalache needs a JRE, found through JAVA_HOME.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import shutil
import socket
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


def apalache_endpoint() -> str:
    """The `--server-endpoint` of a localhost port reserved for this run's own Apalache.

    Quint attaches to whatever server already listens on its endpoint (default
    `localhost:8822`) and kills the server it spawned when it exits, so two runs
    sharing an endpoint would use, and then lose, one another's server.
    """
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
        probe.bind(("127.0.0.1", 0))
        return f"--server-endpoint=localhost:{probe.getsockname()[1]}"


# What Apalache prints when another process bound the reserved port first: the
# probe socket frees it before Apalache binds it.
BIND_FAILED = "Failed to bind to address"


def run_verify(args: list[str]) -> tuple[int, str]:
    """Runs one `quint verify` on its own Apalache server, on a fresh port again
    when another process took the reserved one before this run's server bound it."""
    for _ in range(5):
        full = [*args, apalache_endpoint()]
        print("Running: quint", " ".join(full), flush=True)
        run = subprocess.run([binary(), *full], capture_output=True, text=True,
                             encoding="utf-8", errors="replace")
        output = run.stdout + run.stderr
        print(output, end="", flush=True)
        if BIND_FAILED not in output:
            break
    return run.returncode, output


def verifier(options: argparse.Namespace) -> list[str]:
    """The Apalache tuning of one `quint verify`."""
    args: list[str] = []
    if getattr(options, "invariants_after", False):
        config = pathlib.Path("apalache-tuning.json").resolve()
        config.write_text(json.dumps({"checker": {"tuning": {"search.invariant.mode": "after"}}}),
                          encoding="utf-8")
        args.append(f"--apalache-config={config}")
    return args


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


def checkers(options: argparse.Namespace, simulated: bool = True) -> str:
    """Which checkers ran, with their sample counts and step bounds."""
    simulated = simulated and options.samples > 0
    parts = [f"quint run {options.samples} samples x {options.steps} steps"] if simulated else []
    if options.verify is not None:
        parts.append(f"Apalache {options.verify} steps")
    return ", ".join(parts)


def check(options: argparse.Namespace) -> int:
    spec = str(options.spec)
    if quint("typecheck", spec):
        return 1
    run = ["run", spec, f"--main={options.module}", f"--invariant={options.invariant}"]
    if quint(*run, f"--max-samples={options.samples}", f"--max-steps={options.steps}"):
        return 1
    if options.verify is not None and run_verify([
        "verify", spec, f"--main={options.module}", f"--invariant={options.invariant}",
        f"--max-steps={options.verify}", *verifier(options),
    ])[0]:
        return 1
    print(f"CHECKED: {options.module} satisfies {options.invariant} ({checkers(options)})", flush=True)
    return 0


def observed(args: list[str]) -> bool:
    """Runs one observation search; true only when Quint reports `[observed]`."""
    if args[0] == "verify":
        returncode, output = run_verify(args)
    else:
        print("Running: quint", " ".join(args), flush=True)
        run = subprocess.run([binary(), *args], capture_output=True, text=True,
                             encoding="utf-8", errors="replace")
        returncode, output = run.returncode, run.stdout + run.stderr
        print(output, end="", flush=True)
    return returncode == 0 and "[observed]" in output


def witness(options: argparse.Namespace) -> int:
    spec = str(options.spec)
    if quint("typecheck", spec):
        return 1
    search = [spec, f"--main={options.module}", f"--observation={options.scenario}", "--no-invariant"]
    if options.samples == 0 and options.verify is None:
        print("ERROR: witness with --samples 0 needs --verify N", flush=True)
        return 2
    reached = options.samples == 0 or observed(
        ["run", *search, f"--max-samples={options.samples}", f"--max-steps={options.steps}"])
    if reached and options.verify is not None:
        reached = observed(["verify", *search, f"--max-steps={options.verify}"])
    if not reached:
        print(f"ERROR: NOT WITNESSED: no run of {options.module} reached {options.scenario} "
              f"({checkers(options)}); the scenario is unreachable or the bounds are too small",
              flush=True)
        return 1
    print(f"WITNESSED: {options.module} reaches {options.scenario} ({checkers(options)})", flush=True)
    return 0


def refute(options: argparse.Namespace) -> int:
    spec = str(options.spec)
    if quint("typecheck", spec):
        return 1
    args = ["verify", spec, f"--main={options.module}", f"--invariant={options.invariant}",
            f"--max-steps={options.verify}", *verifier(options)]
    returncode, output = run_verify(args)
    if returncode != 0 and "[violation]" in output:
        print(f"REFUTED: {options.module} violates {options.invariant} "
              f"({checkers(options, simulated=False)})", flush=True)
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
        if quint("test", str(module), "--main=Replay", "--max-samples=1", "--backend=typescript"):
            return 1
    steps = sum(run.count(".then(replay(") for run in runs)
    print(f"REPLAYED: {len(traces)} trace(s), {steps} step(s) through {trace_module} "
          "(quint test, TypeScript evaluator, 1 sample)", flush=True)
    return 0


def main(argv: list[str]) -> int:
    # Quint and Apalache print non-ASCII marks; never let the console codec drop a verdict.
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    modes = parser.add_subparsers(dest="mode", required=True)
    checking = modes.add_parser("check")
    checking.add_argument("spec", type=pathlib.Path)
    checking.add_argument("module")
    checking.add_argument("invariant")
    checking.add_argument("--samples", type=int, default=10_000)
    checking.add_argument("--steps", type=int, default=16)
    checking.add_argument("--verify", type=int)
    checking.add_argument("--invariants-after", action="store_true")
    refuting = modes.add_parser("refute")
    refuting.add_argument("spec", type=pathlib.Path)
    refuting.add_argument("module")
    refuting.add_argument("invariant")
    refuting.add_argument("--verify", type=int, required=True)
    refuting.add_argument("--invariants-after", action="store_true")
    witnessing = modes.add_parser("witness")
    witnessing.add_argument("spec", type=pathlib.Path)
    witnessing.add_argument("module")
    witnessing.add_argument("scenario")
    witnessing.add_argument("--samples", type=int, default=10_000)
    witnessing.add_argument("--steps", type=int, default=16)
    witnessing.add_argument("--verify", type=int)
    tracing = modes.add_parser("trace")
    tracing.add_argument("spec", type=pathlib.Path)
    tracing.add_argument("traces", type=pathlib.Path, nargs="+")
    tracing.add_argument("--module", help="Trace module name (defaults to the spec file stem)")
    options = parser.parse_args(argv[1:])
    # Every path the run needs is made absolute before it leaves the caller's directory.
    os.environ["QUINT"] = os.path.abspath(binary())
    options.spec = options.spec.resolve()
    if options.mode == "trace":
        options.traces = [trace.resolve() for trace in options.traces]
    caller = os.getcwd()
    with tempfile.TemporaryDirectory(prefix="quint-run-") as scratch:
        os.chdir(scratch)
        try:
            return dispatch(options)
        finally:
            os.chdir(caller)


def dispatch(options: argparse.Namespace) -> int:
    if options.mode == "check":
        return check(options)
    if options.mode == "refute":
        return refute(options)
    if options.mode == "witness":
        return witness(options)
    return replay(options.spec, options.traces, options.module or options.spec.stem)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
