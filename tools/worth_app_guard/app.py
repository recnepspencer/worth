"""What every rule reads: the app's production Rust, its Cargo manifests,
its guard manifest, and the names the app gives WORTH types."""
from __future__ import annotations

import functools
import pathlib
from dataclasses import dataclass, field

from worth_app_guard import cargo
from worth_app_guard.names import Names, resolve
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
    def dependencies(self) -> dict[str, list[cargo.Dependency]]:
        return {m.rel: cargo.dependencies(m, self.workspaces, self.root) for m in self.manifests}

    def package_of(self, s: Source) -> cargo.Manifest | None:
        """The package manifest nearest above a source file."""
        packages = {pathlib.PurePosixPath(m.rel).parent: m for m in self.manifests if m.package}
        here = pathlib.PurePosixPath(s.path).parent
        return next((packages[d] for d in (here, *here.parents) if d in packages), None)

    @functools.cache
    def names(self, *roots: str) -> Names:
        """Where `roots`, and every rename or plain alias of them, are in scope."""
        return resolve(self.sources, frozenset(roots))
