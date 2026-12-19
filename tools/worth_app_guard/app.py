"""What every rule reads: the app's production Rust, its Cargo manifests,
its guard manifest, and the names the app gives WORTH types."""
from __future__ import annotations

import functools
import pathlib
import re
from dataclasses import dataclass, field

from worth_app_guard import cargo
from worth_app_guard.policy import Policy
from worth_app_guard.source import Source


@dataclass(eq=False)
class App:
    root: pathlib.Path
    sources: list[Source]
    manifests: list[cargo.Manifest]
    policy: Policy
    clippy_configs: list[str]  # every clippy.toml / .clippy.toml, relative to root
    workspaces: cargo.Workspaces = field(default_factory=cargo.Workspaces)

    @functools.cached_property
    def local_packages(self) -> set[str]:
        return cargo.local_packages(self.manifests, self.workspaces)

    @functools.cached_property
    def dependencies(self) -> dict[str, list[cargo.Dependency]]:
        return {m.rel: cargo.dependencies(m, self.workspaces) for m in self.manifests}

    @functools.cache
    def names(self, ident: str) -> frozenset[str]:
        """`ident` and every name the app binds to it, through `use .. as`
        renames and `type` aliases, transitively and across files."""
        found = {ident}
        while True:
            alt = "|".join(sorted(map(re.escape, found)))
            renamed = re.compile(rf"\b(?:{alt})\s+as\s+(\w+)")
            aliased = re.compile(rf"\btype\s+(\w+)\b[^=;]*=\s*(?:[\w:]*::)?(?:{alt})\b\s*(?:<[^;]*)?;")
            more = {m.group(1) for s in self.sources for p in (renamed, aliased)
                    for m in p.finditer(s.code)} - {"_"}
            if more <= found:
                return frozenset(found)
            found |= more


def alternation(names: frozenset[str]) -> str:
    return "(?:" + "|".join(sorted(map(re.escape, names))) + ")"
