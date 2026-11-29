#!/usr/bin/env python3
"""Fast local gate for the Query line and the crates beneath it.

    python scripts/ci/query_gate.py                  current workspace ordinary cases (partial)
    python scripts/ci/query_gate.py --full           complete existing Query-line gate
    python scripts/ci/query_gate.py relational,bank  the named suites
    python scripts/ci/query_gate.py root-landing     full root qualification with compiler/proof receipts
    python scripts/ci/query_gate.py query-landing    all normal Query suites and docs
    python scripts/ci/query_gate.py bank-landing     all normal Bank suites and docs
    python scripts/ci/query_gate.py --list           suite names

Governed workspaces use one census/prebuild execution for every selected suite.
Category prefixes govern selection. External fixture and scheduled suites retain
their explicit process scheduling.

Results go to target/query-gate (or --out): <suite>.json and one log per
build, chunk and command. The exit code is 0 only when every suite is green.
"""
import json
import os
import shutil
import subprocess
import sys
import time
import tomllib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from query_gate_artifacts import test_binaries
from query_gate_diagnostics import failed_tests, report_failed_command
from query_gate_environment import environment, require_build_identity, verification_identity
from query_gate_prebuild import GatePrebuild, PrerequisiteFailure, refused_scale_suites
from query_gate_cost import CostGate, DOC_SUITES, SUITE_ALIASES, governed
from query_gate_cargo import GateCargoRunner as CargoRunner
from lane_environment import validate as validate_environment

from query_gate_courts import (
    BANK, BEFORE, BOUNDARY, FIXTURE, FIXTURE_PACKAGES, GROUPS, LOWER, QUERY,
    ROOT, ROOT_TESTS, TEST_SUITES, packages, selected, CATEGORY_SUITES,
)


def in_class(name, cost_class):
    return cost_class in name.split("::")[:-1]


# The root Execution owner still needs one authority configuration per process.
# Its migration is owned by Track A1. Governed fixture tests use serial paths.
PROCESS_PER_CASE = {
    ("execution", "worth-execution"),
}

def clippy(*selection):
    return ["cargo", "clippy", *selection, "--all-targets", "--", "-D", "warnings"]

def bash():
    # On Windows a bare `bash` can resolve to the WSL launcher.
    for candidate in ("C:/Program Files/Git/bin/bash.exe", "C:/Program Files/Git/usr/bin/bash.exe"):
        if Path(candidate).exists():
            return candidate
    return shutil.which("bash") or "bash"

def powershell():
    return shutil.which("pwsh") or shutil.which("powershell") or "pwsh"

def consumer_doctest_commands():
    configuration = tomllib.loads(
        (ROOT / "tools/boundary-check/config/consumer-docs.toml").read_text(encoding="utf-8")
    )
    by_workspace = {
        selection["manifest"]: list(selection["packages"])
        for selection in configuration["doctests"]
    }
    fences = tomllib.loads(
        (ROOT / "tools/boundary-check/config/compile-fail-fences.toml").read_text(encoding="utf-8")
    )
    for fence in fences["fences"]:
        if fence.get("runner") != "rustdoc":
            continue
        fixture = (ROOT / fence["fixture"]).read_text(encoding="utf-8")
        if not all(f"```compile_fail,{code}" in fixture for code in fence["expected_codes"]):
            raise ValueError(f"Missing rustdoc fence {fence['id']} in {fence['fixture']}")
        manifest = tomllib.loads((ROOT / fence["crate_manifest"]).read_text(encoding="utf-8"))
        package = manifest["package"]["name"]
        selection = by_workspace.setdefault(fence["workspace_manifest"], [])
        if package not in selection:
            selection.append(package)
    return [
        ("doc-" + Path(manifest).parent.name,
         ["cargo", "test", "--doc", "--no-fail-fast",
          "--manifest-path", manifest, *packages(*selection)])
        for manifest, selection in by_workspace.items()
    ] + [
        ("doc-owning-fixtures", ["cargo", "test", "--manifest-path", FIXTURE,
         "-p", "worth-query-consumer-root", "-p", "worth-query-topology-entry",
         "--bins", "--lib", "--no-fail-fast", "--",
         "compiled_examples_match_consumer_documents"]),
        ("doc-owning-examples", ["cargo", "test", "--manifest-path", QUERY,
         *packages("worth-query-declaration", "worth-query-execution", "worth-query-publication",
                   "worth-query-host", "worth-query-certification"),
         "--example", "authored_workflow", "--example", "ordinary_product_workflow",
         "--no-fail-fast"]),
    ]


def bank_format_commands():
    # Bank exceeds Windows' rustfmt argument limit when formatted as one workspace.
    base = (ROOT / BANK).parent
    members = tomllib.loads((base / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["members"]
    manifests = {directory / "Cargo.toml" for member in members for directory in base.glob(member)}
    names = sorted(tomllib.loads(path.read_text(encoding="utf-8"))["package"]["name"]
                   for path in manifests)
    return [("fmt-" + name, ["cargo", "fmt", "--manifest-path", BANK, "-p", name, "--", "--check"])
            for name in names]


# suite -> [(label, command)], one command at a time
COMMAND_SUITES = {
    "tooling": [
        ("qualification-harness", [sys.executable, "-m", "unittest", "discover", "-s", "scripts/ci", "-p", "test_*.py"]),
        ("compiler-receipts", [sys.executable, "-m", "unittest", "discover", "-s", "scripts/test_cost", "-p", "test_*.py"]),
        ("macos-link", [sys.executable, "-m", "unittest", "discover", "-s", "scripts/macos_link", "-t", "."]),
        ("exact-child-accounting", [sys.executable, "-m", "unittest", "discover", "-s", "scripts/test_cost", "-p", "test_account.py"]),
    ],
    "fmt": [
        ("fmt-root", ["cargo", "fmt", "--all", "--", "--check"]),
        ("fmt-query", ["cargo", "fmt", "--manifest-path", QUERY, "--all", "--", "--check"]),
        ("fmt-fixture",
         ["cargo", "fmt", "--manifest-path", FIXTURE, "--all", "--", "--check"]),
    ] + bank_format_commands(),
    "lint-lower": [("clippy-lower", clippy(*packages(*LOWER)))],
    "lint-query": [
        ("clippy-query",
         clippy("--manifest-path", QUERY, "--workspace")),
    ],
    "lint-fixture": [
        ("clippy-fixture", clippy("--manifest-path", FIXTURE, *packages(*FIXTURE_PACKAGES))),
    ],
    "lint-bank": [
        ("clippy-bank", clippy("--manifest-path", BANK, "--workspace")),
    ],
    "wasm": [
        ("wasm-check", ["cargo", "check", "-p", "worth-signal-wasm", "--all-targets"]),
    ],
    "boundary": [
        ("prepare-constitution", [powershell(), "-NoProfile", "-File", "scripts/prepare-constitution-hook.ps1"]),
        ("constitution", [powershell(), "-NoProfile", "-File", "scripts/check-constitution.ps1"]),
        ("line-caps", [bash(), "scripts/ci/check_workspace_rust_line_caps.sh", "dirty"]),
    ],
    "boundary-tests": [
        ("boundary-tests", ["cargo", "test", "--manifest-path", BOUNDARY,
                            "--target-dir", "target/constitution-tools"]),
    ],
    "extra": [
        ("consumer-root",
         ["cargo", "run", "--manifest-path", FIXTURE, "-p", "worth-query-consumer-root"]),
        ("check-query-workspace",
         ["cargo", "check", "--manifest-path", QUERY, "--workspace", "--all-targets"]),
        ("check-root-workspace", ["cargo", "check", "--workspace", "--all-targets"]),
    ],
}

# Environment one command adds over the gate's own.
COMMAND_ENV = {
    "constitution": {"WORTH_CONSTITUTION_PREBUILT": "1"},
}

ORDER = ["tooling", "fmt", "lint-lower", "lint-query", "lint-fixture", "lint-bank",
         "relational", "signal", "execution", "root-rest", "query-execution", "query-rest",
         "query-process", "query-exhaustive", "fixture", "bank", "bank-process",
         "root-doc", "query-doc", "bank-doc", "wasm", "boundary", "boundary-tests", "extra"]
ORDER += [name for name in TEST_SUITES if name.startswith(("query-", "bank-", "root-"))
          and name not in ORDER and not name.endswith("-scale")]


class Gate:
    def __init__(self, out, census=False, affected=None):
        self.out = out
        self.affected = affected
        self.env = environment(ROOT)
        self.explicit_build_identity = os.environ.get("WORTH_IMPLEMENTATION_BUILD_ID")
        if affected is not None:
            validate_environment(os.environ)
            validate_environment(self.env)
            self.env["CARGO_NET_OFFLINE"] = "true"
            self.env["WORTH_CONSTITUTION_ROOT"] = str(ROOT)
            self.env["WORTH_REPO"] = str(ROOT)
            self.explicit_build_identity = None
        if self.explicit_build_identity is not None:
            self.env["WORTH_IMPLEMENTATION_BUILD_ID"] = require_build_identity(self.explicit_build_identity)
        self.built = {}
        self.prepared = set()
        self.census = census
        self.prerequisites = GatePrebuild(ROOT, out / "prebuilt", self.env)
        self.cost = CostGate(ROOT, out / "test-cost", self.env, affected=affected)

    def plan(self, suites):
        first_plan = not self.cost.configured
        self.cost.configure(suites)
        if first_plan and self.explicit_build_identity is None and self.affected is None:
            issued = verification_identity(ROOT, self.cost.output, self.cost.groups)
            if issued is not None:
                self.env["WORTH_IMPLEMENTATION_BUILD_ID"] = issued

    def command(self, label, argv):
        log = self.out / f"{label}.log"
        started = time.time()
        child_environment = dict(self.env, **COMMAND_ENV.get(label, {}))
        if argv[:1] == ["cargo"]:
            code = CargoRunner(ROOT, child_environment)(argv, ROOT, log).returncode
        else:
            with open(log, "w", encoding="utf-8", errors="replace") as sink:
                code = subprocess.run(
                    argv, cwd=ROOT, env=child_environment,
                    stdout=sink, stderr=subprocess.STDOUT,
                ).returncode
        text = log.read_text(encoding="utf-8", errors="replace").splitlines()
        if code != 0:
            report_failed_command(label, code, log, text)
        return {
            "name": label, "argv": argv, "exit": code, "seconds": round(time.time() - started),
            "results": [line for line in text if line.startswith("test result")],
            "failed": failed_tests(text), "log": log.name,
        }

    def build(self, group):
        """Build one group's tests once; return its test binaries."""
        if group in self.built:
            return self.built[group]
        log = self.out / f"group-{group}-build.log"
        started = time.time()
        done = CargoRunner(ROOT, self.env)(
            ["cargo", "test", *GROUPS[group], "--no-run", "--timings"], ROOT, log,
        )
        # Preserve JSON compiler diagnostics even when no test binary was produced.
        log.with_suffix(".jsonl").write_text(done.stdout, encoding="utf-8")
        binaries = test_binaries(done.stdout)
        ok = done.returncode == 0 and binaries
        self.built[group] = (binaries if ok else None, round(time.time() - started), log.name)
        return self.built[group]

    def chunk(self, suite, index, binary, names, extra=()):
        if refused_scale_suites([suite], self.census):
            raise ValueError("ignored scale tests are scheduled-only, outside census execution")
        if suite.endswith("-scale"):
            extra = (*extra, "--include-ignored")
        log = self.out / f"{suite}-chunk-{index:03}.log"
        env = dict(self.env, CARGO_MANIFEST_DIR=binary["cwd"])
        started = time.time()
        with open(log, "w", encoding="utf-8", errors="replace") as sink:
            code = subprocess.run(
                [binary["exe"], *(("--exact", *names, *extra) if binary["harness"] else ())],
                cwd=binary["cwd"], env=env,
                stdout=sink, stderr=subprocess.STDOUT,
            ).returncode
        text = log.read_text(encoding="utf-8", errors="replace").splitlines()
        return {
            "chunk": index, "binary": binary["package"] + ":" + binary["target"],
            "tests": len(names), "exit": code, "failed": failed_tests(text),
            "passed": sum(1 for line in text
                          if line.startswith("test ") and line.rstrip().endswith("... ok")),
            "seconds": round(time.time() - started), "log": log.name,
            "names": names if code != 0 else [],
        }

    def tests(self, suite):
        if refused_scale_suites([suite], self.census):
            raise ValueError("ignored scale tests are scheduled-only, outside census execution")
        if governed(suite):
            return self.cost.run(suite)
        return self._nonlanding_tests(suite)

    def _nonlanding_tests(self, suite):
        group, want, size, workers = TEST_SUITES[suite]
        for label, argv in BEFORE.get(suite, []):
            if label in self.prepared:
                continue
            row = self.command(label, argv)
            if row["exit"] != 0:
                return {"suite": suite, "build": "FAILED", "log": row["log"], "ok": False}
            self.prepared.add(label)
        binaries, build_seconds, build_log = self.build(group)
        if binaries is None:
            return {"suite": suite, "build": "FAILED", "log": build_log, "ok": False}
        shared, alone, whole, exclusive, listing, total = [], [], [], [], [], 0
        prerequisite_binaries = []
        for binary in filter(want, binaries):
            if not binary["harness"]:
                listing.append((binary["package"], binary["target"], 0))
                whole.append(binary)
                prerequisite_binaries.append(binary)
                continue
            env = dict(self.env, CARGO_MANIFEST_DIR=binary["cwd"])
            discovery = subprocess.run(
                [binary["exe"], "--list", "--format", "terse"], cwd=binary["cwd"],
                env=env, capture_output=True, text=True, encoding="utf-8",
                errors="replace",
            )
            if discovery.returncode:
                log = self.out / f"{suite}-{binary['package']}-{binary['target']}-list.log"
                log.write_text(discovery.stdout + discovery.stderr, encoding="utf-8")
                return {"suite": suite, "ok": False, "listing": "FAILED", "log": log.name}
            names = sorted(line[: -len(": test")] for line in discovery.stdout.splitlines()
                           if line.endswith(": test"))
            names = [name for name in names if selected(suite, binary, name)]
            if names:
                prerequisite_binaries.append(binary)
            listing.append((binary["package"], binary["target"], len(names)))
            total += len(names)
            exclusive_names = [n for n in names
                               if group == "fixture" and in_class(n, "exhaustive")]
            exclusive += [(binary, [name], ()) for name in exclusive_names]
            names = [n for n in names if n not in set(exclusive_names)]
            if (suite, binary["package"]) in PROCESS_PER_CASE:
                shared += [(binary, [name], ()) for name in names]
                continue
            probes = [n for n in names if in_class(n, "compile_fail")]
            isolated = [n for n in names if in_class(n, "serial") and n not in probes]
            rest = [n for n in names if n not in set(probes + isolated)]
            shared += [(binary, rest[at:at + size], ()) for at in range(0, len(rest), size)]
            shared += [(binary, [name], ()) for name in isolated]
            alone += [(binary, [name], ()) for name in probes]
            # Boundary outcomes are checked after independent chunks have finished.
        try:
            self.prerequisites.prepare(group, prerequisite_binaries)
        except PrerequisiteFailure as failure:
            return {"suite": suite, "ok": False, "prebuild": "FAILED",
                    "workspace": failure.workspace, "failure": str(failure)}
        jobs = list(enumerate(
            shared + alone + [(binary, [], ()) for binary in whole] + exclusive
        ))
        started = time.time()

        def go(item):
            index, (binary, names, extra) = item
            return self.chunk(suite, index, binary, names, extra)

        workers = max(1, min(workers, (os.cpu_count() or 4) // 2))
        with ThreadPoolExecutor(max_workers=workers) as pool:
            results = list(pool.map(go, jobs[:len(shared)]))
        results += [go(item) for item in jobs[len(shared):]]
        failed = sorted({test for row in results for test in row["failed"]})
        bad_exit = [row["log"] for row in results if row["exit"] != 0 and not row["failed"]]
        return {
            "suite": suite, "tests": total, "binaries": listing,
            "passed": sum(row["passed"] for row in results), "failed": failed,
            "bad_exit": bad_exit, "build_seconds": build_seconds,
            "run_seconds": round(time.time() - started),
            "slowest": sorted(((row["seconds"], row["log"]) for row in results),
                              reverse=True)[:3],
            "ok": not failed and not bad_exit and (bool(total or whole) or suite in CATEGORY_SUITES),
            "chunks": results,
        }

    def commands(self, suite):
        rows = [self.command(label, argv) for label, argv in COMMAND_SUITES[suite]]
        return {
            "suite": suite, "ok": all(row["exit"] == 0 for row in rows),
            "failed": [row["name"] for row in rows if row["exit"] != 0],
            "seconds": sum(row["seconds"] for row in rows), "commands": rows,
        }

    def run(self, suite):
        if governed(suite) and not self.cost.configured:
            self.plan([suite])
        result = self.tests(suite) if suite in TEST_SUITES or suite in DOC_SUITES else self.commands(suite)
        if self.affected is not None:
            result["normal_plan"] = self.affected
        (self.out / f"{suite}.json").write_text(json.dumps(result, indent=1),
                                                encoding="utf-8")
        return result

def main(argv=None, default_suites=None, default_out=None, allowed_suites=None):
    from query_gate_cli import main as dispatch
    return dispatch(sys.modules[__name__], argv, default_suites, default_out, allowed_suites)


if __name__ == "__main__":
    sys.exit(main())
