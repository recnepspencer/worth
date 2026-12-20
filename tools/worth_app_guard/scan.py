"""Scan an app's tree with every rule module and judge it against its ratchets.

Rules are the modules of `rules/`, discovered by file name: `rules/raw_scope.py`
is rule `raw-scope`. A module may register several checks in RULES. Otherwise it exports `check(app) -> Iterable[Finding]`, so a new
rule is one new file. Tests (`tests/` directories, `#[cfg(test)]` items and the
modules they declare out of line), build output and hidden directories are
never scanned.
"""
from __future__ import annotations

import importlib
import pathlib
import subprocess
import tomllib
from dataclasses import dataclass, field
from collections.abc import Callable, Iterable

from worth_app_guard import cargo
from worth_app_guard.app import App
from worth_app_guard.policy import Policy
from worth_app_guard.source import Finding, Source

RULES_DIR = pathlib.Path(__file__).resolve().parent / "rules"
SKIPPED_DIRS = {"target", "tests"}
CLIPPY_CONFIGS = ("clippy.toml", ".clippy.toml")


class ScanError(Exception):
    """The scan cannot be trusted: the run refuses rather than passes."""


Rule = Callable[[App], Iterable[Finding]]


def rule_modules() -> dict[str, Rule]:
    modules = {}
    for path in sorted(RULES_DIR.glob("*.py")):
        if path.stem.startswith("_"):
            continue
        module = importlib.import_module(f"worth_app_guard.rules.{path.stem}")
        default = {path.stem.replace("_", "-"): getattr(module, "check", None)}
        for name, check in getattr(module, "RULES", default).items():
            if not callable(check) or name in modules:
                raise ScanError(f"invalid or duplicate rule {name} in {path.name}")
            modules[name] = check
    return modules


def walk(root: pathlib.Path) -> list[pathlib.Path]:
    files, todo = [], [root]
    while todo:
        for entry in sorted(todo.pop().iterdir()):
            if entry.is_dir():
                if not entry.name.startswith(".") and entry.name not in SKIPPED_DIRS:
                    todo.append(entry)
            elif entry.suffix == ".rs" or entry.name in ("Cargo.toml", *CLIPPY_CONFIGS):
                files.append(entry)
    return files


def test_module_files(sources: list[Source]) -> set[str]:
    """Files `#[cfg(test)] mod name;` declarations load: `name.rs` or
    `name/mod.rs` beside a crate root or `mod.rs`, else under the file's stem,
    below the inline modules holding the declaration (`mod a { mod name; }`
    loads `a/name.rs`)."""
    out = set()
    for s in sources:
        path = pathlib.PurePosixPath(s.path)
        base = path.parent if path.name in ("lib.rs", "main.rs", "mod.rs") else path.with_suffix("")
        for *inline, name in s.test_modules:
            out |= {str(base.joinpath(*inline, f"{name}.rs")), str(base.joinpath(*inline, name, "mod.rs"))}
    return out


def load_app(root: pathlib.Path, policy: Policy) -> App:
    files = walk(root)
    rel = {f: f.relative_to(root).as_posix() for f in files}
    try:
        sources = [Source(rel[f], f.read_text()) for f in files if f.suffix == ".rs"]
        manifests = [cargo.load(f, rel[f]) for f in files if f.name == "Cargo.toml"]
    except (OSError, UnicodeDecodeError, tomllib.TOMLDecodeError) as e:
        raise ScanError(f"cannot read the app: {e}") from e
    if not sources and not manifests:
        raise ScanError(f"{root} holds no Rust source or Cargo.toml to scan")
    excluded = test_module_files(sources)
    sources = [s for s in sources if s.path not in excluded]
    configs = [rel[f] for f in files if f.name in CLIPPY_CONFIGS]
    return App(root, sources, manifests, policy, configs)


def changed_paths(root: pathlib.Path, ref: str) -> set[str]:
    """Paths under `root`, relative to it, that differ from `ref` or are new."""
    def git(*args: str) -> list[str]:
        run = subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True)
        if run.returncode:
            raise ScanError(f"git {' '.join(args)} failed: {run.stderr.strip()}")
        return [line for line in run.stdout.splitlines() if line]
    return {*git("diff", "--name-only", "--relative", ref, "--", "."),
            *git("ls-files", "--others", "--exclude-standard", "--", ".")}


@dataclass
class Report:
    violations: list[tuple[str, Finding]] = field(default_factory=list)
    advisories: list[tuple[str, Finding]] = field(default_factory=list)
    stale: list[str] = field(default_factory=list)
    ratcheted: list[str] = field(default_factory=list)

    def failed(self, strict_advisories: bool) -> bool:
        return bool(self.violations or self.stale or (strict_advisories and self.advisories))


def judge(app: App, rules: dict[str, Rule], changed: set[str] | None) -> Report:
    """Run every rule; hold errors to their ratchets. With `changed`, judge
    only findings and ratchets in those paths."""
    report, errors = Report(), {}
    for name, check in rules.items():
        for finding in check(app):
            if changed is not None and finding.path not in changed:
                continue
            if finding.severity == "advisory":
                report.advisories.append((name, finding))
            else:
                errors.setdefault((name, finding.path), []).append(finding)
    keys = set(errors) | {k for k in app.policy.ratchets if changed is None or k[1] in changed}
    for key in sorted(keys):
        found, ratchet = errors.get(key, []), app.policy.ratchets.get(key)
        pinned = ratchet.count if ratchet else 0
        if len(found) > pinned:
            report.violations += [(key[0], f) for f in found]
        elif len(found) < pinned:
            report.stale.append(f"{key[1]}: [{key[0]}] ratchet pins {pinned} but {len(found)} "
                                f"remain; lower its count to {len(found)}" + (" (delete it)" if not found else ""))
        elif ratchet:
            report.ratcheted.append(f"{key[1]}: [{key[0]}] {pinned} pinned: {ratchet.reason}")
    return report


def render(report: Report, strict_advisories: bool) -> str:
    lines = [f"{f.path}:{f.line}: error [{rule}] {f.message}" for rule, f in report.violations]
    lines += [f"error [stale-ratchet] {s}" for s in report.stale]
    lines += [f"ratchet {r}" for r in report.ratcheted]
    if report.advisories:
        verdict = "failing under --strict-advisories" if strict_advisories else "not failing"
        lines.append(f"advisories ({len(report.advisories)}, {verdict}):")
        lines += [f"  {f.path}:{f.line}: [{rule}] {f.message}" for rule, f in report.advisories]
    lines.append("FAILED" if report.failed(strict_advisories) else "OK")
    return "\n".join(lines)
