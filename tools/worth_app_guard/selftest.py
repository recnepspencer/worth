"""Selftest: every rule against its fixtures, then the CLI's exit contract.

Each rule needs a `cases/<module>.py` with at least two positive and two
negative fixtures. A fixture runs that one rule over a temporary tree and
must report exactly its errors and advisories. The CLI checks then run
`check.py` itself over temporary trees and git repositories.
"""
from __future__ import annotations

import importlib
import json
import pathlib
import subprocess
import sys
import tempfile
from collections.abc import Callable

from worth_app_guard import policy, scan
from worth_app_guard.cases import APP_CARGO, Case

CHECK = pathlib.Path(__file__).resolve().parent / "check.py"
MIN_CASES = 2


def write(root: pathlib.Path, files: dict[str, str]) -> None:
    for rel, text in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)


def run_case(rule: str, module, case: Case) -> str | None:
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        write(root, case.tree())
        app = scan.load_app(root, policy.parse(case.manifest, {rule}, root))
        found = list(module(app))
    errors = [f for f in found if f.severity == "error"]
    advisories = [f for f in found if f.severity == "advisory"]
    if (len(errors), len(advisories)) == (case.errors, case.advisories):
        return None
    lines = [f"  {f.path}:{f.line} {f.severity}: {f.message}" for f in found]
    return (f"{rule} / {case.name}: expected {case.errors} errors, {case.advisories} advisories; "
            f"got {len(errors)}, {len(advisories)}\n" + "\n".join(lines))


def rule_failures() -> list[str]:
    failures = []
    for rule, module in scan.rule_modules().items():
        stem = rule.replace("-", "_")
        try:
            cases = importlib.import_module(f"worth_app_guard.cases.{stem}").CASES
        except ModuleNotFoundError:
            failures.append(f"{rule}: no cases/{stem}.py")
            continue
        positive = sum(c.positive for c in cases)
        if positive < MIN_CASES or len(cases) - positive < MIN_CASES:
            failures.append(f"{rule}: needs {MIN_CASES} positive and {MIN_CASES} negative cases, "
                            f"has {positive} and {len(cases) - positive}")
        failures += filter(None, (run_case(rule, module, c) for c in cases))
    return failures


def cli(*args: str) -> tuple[int, str]:
    run = subprocess.run([sys.executable, "-B", str(CHECK), *args], capture_output=True, text=True)
    return run.returncode, run.stdout + run.stderr


SCOPED = {"Cargo.toml": APP_CARGO, "src/lib.rs": "mod program;\n",
          "src/program.rs": "const A: ScopeKey = ScopeKey::__from_raw_storage(1);\nconst B: ScopeKey = ScopeKey::__from_raw_storage(2);\n"}
UNCLASSED = {"Cargo.toml": APP_CARGO,
             "src/lib.rs": "#[derive(WorthSchema)]\npub struct L { pub po: EntityRef<Po> }\n"}


def ratchet(count: object, rule: object = "raw-scope", path: str = "src/program.rs") -> dict:
    return {"ratchets": [{"rule": rule, "path": path, "count": count, "reason": "Remove remaining fixture calls"}]}


def check_cli(tmp: pathlib.Path) -> list[str]:
    failures = []

    def expect(name: str, code: int, needle: str, files: dict[str, str] | None, *args: str,
               manifest: dict | None = None) -> None:
        root = tmp / name.replace(" ", "-")
        if files is not None:
            write(root, files)
        extra = []
        if manifest is not None:
            (tmp / f"{root.name}.json").write_text(json.dumps(manifest))
            extra = ["--manifest", str(tmp / f"{root.name}.json")]
        got, out = cli("--root", str(root), *extra, *args)
        if got != code or needle not in out:
            failures.append(f"cli / {name}: expected exit {code} with {needle!r}, got {got}:\n{out}")

    status, out = cli("packages/example")
    if status != 2 or "--root packages/example --manifest packages/example/worth_app_guard.json" not in out:
        failures.append(f"cli / positional root needs the named invocation: {out}")
    expect("nonexistent root", 2, "is not a directory", None)
    expect("empty scan", 2, "no Rust source or Cargo.toml", {"README.md": "no code\n"})
    expect("violation fails", 1, "error [raw-scope]", SCOPED)
    expect("exact ratchet passes", 0, "2 pinned: Remove remaining fixture calls", SCOPED, manifest=ratchet(2))
    expect("over-ratcheted count is stale", 1, "ratchet pins 3 but 2 remain; lower its count to 2",
           SCOPED, manifest=ratchet(3))
    expect("ratchet on a missing file is stale", 1, "lower its count to 0 (delete it)",
           SCOPED, manifest={"ratchets": [*ratchet(2)["ratchets"], *ratchet(1, path="src/gone.rs")["ratchets"]]})
    expect("ratchet never excuses an advisory", 1, "[unclassed-ref] ratchet pins 1 but 0 remain",
           UNCLASSED, manifest=ratchet(1, "unclassed-ref", "src/lib.rs"))
    expect("unknown ratchet rule refuses", 2, "unknown rule", SCOPED, manifest=ratchet(2, "raw-scopes"))
    expect("unknown manifest key refuses", 2, "unknown manifest keys", SCOPED, manifest={"scope_module": "x"})
    malformed = [("doors object", {"landing_doors": {}}, "must be a list of Rust files"),
                 ("non path", {"landing_doors": [42]}, "must name Rust files"),
                 ("missing door", {"landing_doors": ["src/gone.rs"]}, "invalid landing door"),
                 ("parent", {"landing_doors": ["src/../src/lib.rs"]}, "invalid landing door"),
                 ("door directory", {"landing_doors": ["src"]}, "invalid landing door"),
                 ("null ratchets", {"ratchets": None}, "`ratchets` must be a list"),
                 ("object ratchets", {"ratchets": {}}, "`ratchets` must be a list"),
                 ("string count", ratchet("2"), "positive integer count"),
                 ("list rule", ratchet(2, ["raw-scope"]), "unknown rule"),
                 ("blank reason", {"ratchets": [{**ratchet(2)["ratchets"][0], "reason": " "}]}, "needs a reason")]
    for name, manifest, needle in malformed:  # refused before --diff narrows anything
        expect(f"malformed manifest {name}", 2, needle, SCOPED, "--diff", "HEAD", manifest=manifest)
    expect("advisory alone passes", 0, "advisories (1, not failing)", UNCLASSED)
    expect("strict advisories fail", 1, "failing under --strict-advisories", UNCLASSED, "--strict-advisories")
    failures += check_diff(tmp / "diff")
    return failures


def check_diff(root: pathlib.Path) -> list[str]:
    """Under --diff an untouched over-pinned file raises no stale ratchet; a
    changed file is judged, stale ratchet included."""
    failures = []
    files = {**SCOPED, "src/other.rs": "const C: ScopeKey = ScopeKey::__from_raw_storage(3);\n"}
    write(root, files)
    manifest = root.parent / "diff.json"
    manifest.write_text(json.dumps({"ratchets": [
        {"rule": "raw-scope", "path": "src/program.rs", "count": 5, "reason": "Remove remaining fixture calls"},
        {"rule": "raw-scope", "path": "src/other.rs", "count": 1, "reason": "Remove remaining fixture calls"}]}))
    git = ["git", "-C", str(root), "-c", "user.name=guard", "-c", "user.email=guard@example.invalid"]
    for args in (["init", "-q"], ["add", "-A"], ["commit", "-q", "-m", "base"]):
        subprocess.run([*git, *args], check=True, capture_output=True)
    base = ("--root", str(root), "--manifest", str(manifest))
    cases: list[tuple[str, Callable[[], None], tuple[str, ...], int, str, str]] = [
        ("full scan sees the over-pinned file", lambda: None, (), 1, "ratchet pins 5 but 2", ""),
        ("diff leaves an untouched over-pinned file alone", lambda: (root / "src/other.rs").write_text(
            files["src/other.rs"] + "// touched\n"), ("--diff", "HEAD"), 0, "OK", "ratchet pins 5"),
        ("diff judges a changed file", lambda: (root / "src/other.rs").write_text(
            files["src/other.rs"] + "const D: ScopeKey = ScopeKey::__from_raw_storage(4);\n"),
         ("--diff", "HEAD"), 1, "src/other.rs:2: error [raw-scope]", "ratchet pins 5"),
        ("diff judges an untracked file", lambda: (root / "src/new.rs").write_text(
            "const E: ScopeKey = ScopeKey::__from_raw_storage(5);\n"), ("--diff", "HEAD"), 1, "src/new.rs:1: error", ""),
        ("diff with the over-pinned file changed", lambda: (root / "src/program.rs").write_text(
            SCOPED["src/program.rs"] + "// touched\n"), ("--diff", "HEAD"), 1, "ratchet pins 5 but 2", ""),
        ("diff against a missing ref refuses", lambda: None, ("--diff", "no-such-ref"), 2, "git diff", ""),
    ]
    for name, mutate, args, code, needle, absent in cases:
        mutate()
        got, out = cli(*base, *args)
        if got != code or needle not in out or (absent and absent in out):
            failures.append(f"diff / {name}: expected exit {code} with {needle!r}"
                            f"{f' and no {absent!r}' if absent else ''}, got {got}:\n{out}")
    return failures


def main() -> int:
    failures = rule_failures()
    with tempfile.TemporaryDirectory() as tmp:
        failures += check_cli(pathlib.Path(tmp))
    rules = scan.rule_modules()
    total = sum(len(importlib.import_module(f"worth_app_guard.cases.{r.replace('-', '_')}").CASES)
                for r in rules)
    for failure in failures:
        print(f"FAIL {failure}")
    print(f"{len(rules)} rules, {total} rule cases, CLI and --diff contract: "
          + ("FAILED" if failures else "OK"))
    return 1 if failures else 0
