"""An app reaches Public WORTH only through the userland facades.

A Cargo dependency resolving to a `worth-*` package must be a facade
(`v2_guard_rules.USERLAND_FACADE`) or one of the app's own local packages.
In Rust, a path rooted at a `worth_*` crate, or at a key aliasing a
forbidden package, must name an allowed crate the same way.
"""
from __future__ import annotations

import re

from v2_guard_rules import USERLAND_FACADE
from worth_app_guard.app import App
from worth_app_guard.source import Finding

USE_ROOT = re.compile(r"\b(?:use|extern\s+crate)\s+(?:::\s*)?(\w+)")
PATH_ROOT = re.compile(r"(?<![\w:])(?:::\s*)?(\w+)\s*::")
LOCAL_MODULE = re.compile(r"\bmod\s+(\w+)")


def crate(package: str) -> str:
    return package.replace("-", "_")


def forbidden(package: str, local: set[str]) -> bool:
    return package.startswith("worth-") and package not in USERLAND_FACADE and package not in local


def check(app: App):
    local = app.local_packages
    allowed = {crate(p) for p in USERLAND_FACADE | local}
    banned_keys = set()
    for path, deps in app.dependencies.items():
        for dep in deps:
            if not forbidden(dep.package, local):
                allowed.add(crate(dep.key))
            else:
                banned_keys.add(crate(dep.key))
                alias = "" if dep.key == dep.package else f" (as `{dep.key}`)"
                yield Finding(path, dep.line, f"[{dep.table}] depends on {dep.package}{alias}; "
                                              f"depend only on {sorted(USERLAND_FACADE)} or local packages")
    modules = {m.group(1) for s in app.sources for m in LOCAL_MODULE.finditer(s.code)}
    for s in app.sources:
        seen = set()
        for pattern in (USE_ROOT, PATH_ROOT):
            for m in pattern.finditer(s.code):
                root = m.group(1)
                if m.start(1) in seen or root in modules or root in allowed:
                    continue
                if root in banned_keys or root.startswith("worth_"):
                    seen.add(m.start(1))
                    yield Finding(s.path, s.line(m.start(1)),
                                  f"`{root}` is not a userland facade; import through {sorted(USERLAND_FACADE)}")
