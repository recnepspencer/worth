"""An app reaches Public WORTH only through the userland facades.

A Cargo dependency resolving to a `worth-*` package must be a facade
(`v2_guard_rules.USERLAND_FACADE`) or the app's own code: a `path`
dependency inside the root. A git, registry or outside-path dependency on
any other `worth-*` package is refused, even when a local crate shares its
name. In Rust, each file is judged against its own package's dependencies:
a path rooted at a `worth_*` crate, or at a key naming a refused package,
must be a facade, a lawful dependency of that package, or the package itself.
"""
from __future__ import annotations

import re

from v2_guard_rules import USERLAND_FACADE
from worth_app_guard.app import App
from worth_app_guard.cargo import Dependency
from worth_app_guard.source import Finding

USE_ROOT = re.compile(r"\b(?:use|extern\s+crate)\s+(?:::\s*)?(\w+)")
PATH_ROOT = re.compile(r"(?<![\w:])(?:::\s*)?(\w+)\s*::")
LOCAL_MODULE = re.compile(r"\bmod\s+(\w+)")
FACADES = sorted(USERLAND_FACADE)


def crate(package: str) -> str:
    return package.replace("-", "_")


def refused(dep: Dependency) -> bool:
    # Settlement is a platform implementation even in a combined checkout.
    if dep.package == "worth-query-settle":
        return True
    return dep.package.startswith("worth-") and dep.package not in USERLAND_FACADE and not dep.local


def check(app: App):
    for path, deps in app.dependencies.items():
        for dep in filter(refused, deps):
            alias = "" if dep.key == dep.package else f" (as `{dep.key}`)"
            yield Finding(path, dep.line, f"[{dep.table}] depends on {dep.package}{alias}; "
                                          f"depend only on {FACADES} or the app's own path crates")
    modules: dict[str | None, set[str]] = {}  # a package's own module names, by its manifest
    for s in app.sources:
        package = app.package_of(s)
        modules.setdefault(package and package.rel, set()).update(
            m.group(1) for m in LOCAL_MODULE.finditer(s.code))
    for s in app.sources:
        package = app.package_of(s)
        own = modules[package and package.rel]
        deps = app.dependencies[package.rel] if package else []
        allowed = {crate(p) for p in USERLAND_FACADE}
        allowed |= {crate(d.key) for d in deps if not refused(d)}
        allowed |= {crate(package.package)} if package else set()
        banned = {crate(d.key) for d in deps if refused(d)}
        seen = set()
        for pattern in (USE_ROOT, PATH_ROOT):
            for m in pattern.finditer(s.code):
                root = m.group(1)
                if m.start(1) in seen or root in own or (root in allowed and root not in banned):
                    continue
                if root in banned or root.startswith("worth_"):
                    seen.add(m.start(1))
                    yield Finding(s.path, s.line(m.start(1)),
                                  f"`{root}` is not a userland facade; import through {FACADES}")
