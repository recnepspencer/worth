#!/usr/bin/env python3
"""Run independent `run_quint.py` calls concurrently and report each one whole.

Usage:
  python3 tools/quint/run_batch.py [--jobs N] [--fail-fast] <<'EOF'
  check proofs/quint/Model.qnt Production safety --samples 20000 --steps 24 --verify 4
  refute proofs/quint/Model.qnt SomeMutant safety --verify 4
  EOF

Each non-blank line of standard input not starting with `#` is the shell-quoted
argument list of one `tools/quint/run_quint.py` call, unchanged: the batch adds,
drops or rewrites no sample count, step bound or mutant. At most N calls run at
once (default min(4, CPU count)); each `run_quint.py` call isolates itself (its
own scratch directory and Apalache server port), so concurrent calls never
collide. Every call's output is printed whole, in input order, then a summary
table. Exits non-zero when any call fails. `--fail-fast` starts no further call
after a failure and reports the calls it never started as not run.

`outcomes` is the same scheduler for suite scripts that build their own calls.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import dataclasses
import os
import pathlib
import shlex
import subprocess
import sys
import threading
import time
from collections.abc import Iterator

RUNNER = pathlib.Path(__file__).resolve().with_name("run_quint.py")


@dataclasses.dataclass(frozen=True)
class Outcome:
    """One `run_quint.py` call: its arguments, exit status (None when never started) and output."""

    args: list[str]
    returncode: int | None
    output: str
    seconds: float

    @property
    def passed(self) -> bool:
        return self.returncode == 0


def default_jobs() -> int:
    return min(4, os.cpu_count() or 2)


def ci_shard(rows: list, arguments) -> list:
    """Partition the original rows before reporting or running trace mutations."""
    index = int(os.environ.get("QUINT_SHARD", "1"))
    count = int(os.environ.get("QUINT_SHARDS", "1"))
    solo = os.environ.get("QUINT_SOLO", "")
    if not 1 <= index <= count:
        raise ValueError("invalid Quint shard")
    if solo:
        checks = [row for row in rows if arguments(row)[0] == "check" and arguments(row)[2] == solo]
        if len(checks) != 1 or count < 2:
            raise ValueError(f"expected one isolated check for {solo}")
        if index == count:
            return checks
        rows = [row for row in rows if row not in checks]
        count -= 1
    selected = rows[index - 1::count]
    if not selected:
        raise ValueError("empty Quint shard")
    return selected


def outcomes(calls: list[list[str]], jobs: int, fail_fast: bool = False) -> Iterator[Outcome]:
    """Runs every call, at most `jobs` at once, yielding outcomes in call order."""
    failed = threading.Event()

    def run(args: list[str]) -> Outcome:
        if fail_fast and failed.is_set():
            return Outcome(args, None, "", 0.0)
        started = time.monotonic()
        result = subprocess.run([sys.executable, str(RUNNER), *args], capture_output=True, text=True,
                                encoding="utf-8", errors="replace")
        if result.returncode != 0:
            failed.set()
        return Outcome(args, result.returncode, result.stdout + result.stderr, time.monotonic() - started)

    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        yield from pool.map(run, calls)


def parse_calls(text: str) -> list[list[str]]:
    lines = (line.strip() for line in text.splitlines())
    return [shlex.split(line) for line in lines if line and not line.startswith("#")]


def verdict(outcome: Outcome) -> str:
    if outcome.returncode is None:
        return "NOT RUN"
    return "passed" if outcome.passed else f"FAILED (exit {outcome.returncode})"


def print_outcome(outcome: Outcome, grouped: bool) -> None:
    command = "run_quint.py " + shlex.join(outcome.args)
    if outcome.returncode is None:
        print(f"{command}: not run (an earlier call failed and --fail-fast is set)", flush=True)
        return
    if grouped:
        print(f"::group::{command} ({outcome.seconds:.0f} s, {verdict(outcome)})")
    else:
        print(f"==> {command} ({outcome.seconds:.0f} s, {verdict(outcome)})")
    print(outcome.output, end="" if outcome.output.endswith("\n") else "\n")
    if grouped:
        print("::endgroup::")
    if not outcome.passed:
        prefix = "::error::" if grouped else "ERROR: "
        print(f"{prefix}{command} failed with exit {outcome.returncode}", flush=True)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--jobs", type=int, default=default_jobs())
    parser.add_argument("--fail-fast", action="store_true")
    options = parser.parse_args(argv[1:])
    if options.jobs < 1:
        parser.error("--jobs must be at least 1")
    calls = parse_calls(sys.stdin.read())
    if not calls:
        print("ERROR: no run_quint.py call on standard input", file=sys.stderr)
        return 2
    calls = ci_shard(calls, lambda args: args)
    grouped = os.environ.get("GITHUB_ACTIONS") == "true"
    print(f"Running {len(calls)} run_quint.py call(s), {options.jobs} at a time", flush=True)
    finished = []
    for outcome in outcomes(calls, options.jobs, options.fail_fast):
        print_outcome(outcome, grouped)
        finished.append(outcome)
    print("\n| Call | Result | Seconds |\n|---|---|---|")
    for outcome in finished:
        print(f"| `{shlex.join(outcome.args)}` | {verdict(outcome)} | {outcome.seconds:.0f} |")
    failures = sum(not outcome.passed for outcome in finished)
    print(f"\n{len(finished) - failures}/{len(finished)} call(s) passed", flush=True)
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
