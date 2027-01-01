#!/usr/bin/env python3
"""Verify every WORTH v2 Verus production kernel and kill its body mutants.

Usage:
  python3 tools/verus/kernel_suite.py check   [--kernels a,b] [--jobs N]
  python3 tools/verus/kernel_suite.py mutants [label] [--kernels a,b] [--jobs N]
  python3 tools/verus/kernel_suite.py all     [--kernels a,b] [--jobs N]

`check` runs `tools/verus/run_verus.py check <kernel> --crate-type lib` with
`--min-verified` set to the kernel's recorded count and fails on any error.

`mutants` copies a kernel's directory, with all external modules it
mounts, to the same repository-relative paths under a temporary directory,
applies one mutation to a production body there, and requires `run_verus.py` to
refuse the copy with Verus errors and no Rust compile error. The checkout is
never edited. `label` keeps only the mutants whose label contains it.

`--kernels` names the kernels to check and whose mutants to kill (default
`all`); an unknown name is refused. `--jobs` runs that many Verus invocations
at once (default min(CPU count, 8)). Each invocation is independent (a kernel
in its own directory, a mutant in its own temporary copy), and rows print in
the fixed kernel and mutant order whatever finishes first.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
RUNNER = ROOT / "tools/verus/run_verus.py"
RESULT_RE = re.compile(r"verification results::\s*(\d+)\s+verified,\s*(\d+)\s+errors")

# name -> (kernel root file, exact verified count)
KERNELS: dict[str, tuple[str, int]] = {
    "exact_sum": ("crates/worth-value/src/summary/exact_sum/mod.rs", 8),
    "value_codec": ("crates/worth-value/src/codec/kernel/mod.rs", 15),
    "merge": ("crates/worth-merge/src/lib.rs", 121),
    "ptree_plan": ("crates/worth-ptree/src/kernel/mod.rs", 33),
    "signal": ("crates/worth-signal/src/kernel/mod.rs", 48),
    "store": ("crates/worth-store/src/kernel/mod.rs", 78),
    "relational": ("crates/worth-relational/src/kernel/mod.rs", 192),
    "home": ("crates/worth-home/src/kernel/mod.rs", 1),
    "exec": ("crates/worth-exec/src/kernel/mod.rs", 29),
    "authz": ("crates/worth-authz/src/kernel/mod.rs", 58),
    "query_decl": ("crates/worth-query-decl/src/kernel/mod.rs", 2),
    "query_host": ("crates/worth-query-runtime/src/kernel/mod.rs", 31),
    "query_settle": ("crates/worth-query-settle/src/kernel/mod.rs", 5),
    "answer_family": ("crates/worth-jobs/src/kernel/mod.rs", 14),
    "job_admission": ("crates/worth-relational/src/kernel/job_admission.rs", 8),
}

# The mutants live beside this suite; it runs as a script and is loaded by
# `tools/proof_scope.py` from its path, so the sibling is found by path too.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from run_verus import collect_module_closure  # noqa: E402
from kernel_mutants import MUTANTS  # noqa: E402  (after the path it needs)


def run_verus(target: pathlib.Path, min_verified: int) -> tuple[int, str]:
    proc = subprocess.run(
        [sys.executable, str(RUNNER), "check", str(target), "--min-verified", str(min_verified),
         "--crate-type", "lib"],
        cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace",
    )
    return proc.returncode, proc.stdout + "\n" + proc.stderr


def results(output: str) -> tuple[int, int] | None:
    found = RESULT_RE.findall(output)
    return (int(found[-1][0]), int(found[-1][1])) if found else None


def default_jobs() -> int:
    return min(os.cpu_count() or 4, 8)


def selected_kernels(names: str) -> list[str]:
    """The kernels a `--kernels` list names, in suite order; unknown names are refused."""
    if names.strip() == "all":
        return list(KERNELS)
    requested = [name.strip() for name in names.split(",") if name.strip()]
    unknown = sorted(set(requested) - set(KERNELS))
    if not requested or unknown:
        raise SystemExit(f"ERROR: unknown Verus kernel(s) {unknown or [names]}; "
                         f"known: {', '.join(KERNELS)} (or `all`)")
    return [name for name in KERNELS if name in requested]


def check(kernels: list[str], jobs: int) -> bool:
    def verify(name: str) -> tuple[str, int, str]:
        target, expected = KERNELS[name]
        code, output = run_verus(ROOT / target, expected)
        return name, code, output

    ok = True
    total = 0
    print("| Kernel | Root | Verified | Errors |\n|---|---|---|---|")
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        for name, code, output in pool.map(verify, kernels):
            target, expected = KERNELS[name]
            counted = results(output)
            verified, errors = counted if counted else ("-", "-")
            if code != 0 or counted is None or counted[0] != expected or counted[1] != 0:
                ok = False
                print(output, file=sys.stderr)
            else:
                total += expected
            print(f"| `{name}` | `{target}` | {verified} | {errors} |", flush=True)
    print(f"\n{total} verified across {len(kernels)} kernel(s), "
          f"{'0 errors' if ok else 'FAILED'}", flush=True)
    return ok


def kill(label: str, kernel: str, relative: str, production: str, mutant: str) -> tuple[bool, str, str]:
    """Runs one mutant; returns whether it died, its table row and its diagnostic."""
    target = ROOT / KERNELS[kernel][0]
    with tempfile.TemporaryDirectory(prefix="verus-mutant-") as scratch:
        copy = pathlib.Path(scratch) / target.parent.relative_to(ROOT)
        shutil.copytree(target.parent, copy, ignore=shutil.ignore_patterns("target"))
        for source in collect_module_closure(target)[0]:
            if not source.is_relative_to(target.parent):
                destination = pathlib.Path(scratch) / source.relative_to(ROOT)
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source, destination)
        mutated = copy / relative
        source = mutated.read_text(encoding="utf-8")
        if source.count(production) != 1:
            diagnostic = f"{label}: production text occurs {source.count(production)} times in {relative}"
            return False, f"| {label} | `{kernel}` | ANCHOR MISSING | - |", diagnostic
        mutated.write_text(source.replace(production, mutant), encoding="utf-8")
        code, output = run_verus(copy / target.name, 1)
    counted = results(output)
    killed = code != 0 and "error[E" not in output and counted is not None and counted[1] >= 1
    row = (f"| {label} | `{kernel}` | {'killed' if killed else 'SURVIVED'} "
           f"| {counted[1] if counted else '-'} |")
    return killed, row, "" if killed else f"{label}: survived or failed to compile\n{output}"


def mutants(kernels: list[str], only: str | None, jobs: int) -> bool:
    print("| Mutant | Kernel | Result | Verus errors |\n|---|---|---|---|")
    selected = [m for m in MUTANTS if m[1] in kernels and (only is None or only in m[0])]
    killed = 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        for died, row, diagnostic in pool.map(lambda mutant: kill(*mutant), selected):
            if diagnostic:
                print(diagnostic, file=sys.stderr)
            killed += died
            print(row, flush=True)
    survived = len(selected) - killed
    print(f"\n{killed}/{len(selected)} mutants killed, {survived} survived", flush=True)
    return bool(selected) and survived == 0


def parse_options(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("command", nargs="?", default="all", choices=["check", "mutants", "all"])
    parser.add_argument("label", nargs="?", help="mutants only: keep labels containing this text")
    parser.add_argument("--kernel", action="append", help="one kernel name, repeatable")
    parser.add_argument("--kernels", default="all", help="comma-separated kernel names, or `all`")
    parser.add_argument("--jobs", type=int, default=default_jobs(), help="parallel Verus invocations")
    options = parser.parse_args(argv[1:])
    if options.kernel:
        if options.kernels != "all":
            parser.error("use either --kernel or --kernels")
        options.kernels = ",".join(options.kernel)
    if options.jobs < 1:
        parser.error("--jobs must be at least 1")
    if options.label is not None and options.command != "mutants":
        parser.error("a mutant label is accepted only by `mutants`")
    return options


def main(argv: list[str]) -> int:
    options = parse_options(argv)
    kernels = selected_kernels(options.kernels)
    if options.command == "check":
        return 0 if check(kernels, options.jobs) else 1
    if options.command == "mutants":
        return 0 if mutants(kernels, options.label, options.jobs) else 1
    return 0 if check(kernels, options.jobs) & mutants(kernels, None, options.jobs) else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
