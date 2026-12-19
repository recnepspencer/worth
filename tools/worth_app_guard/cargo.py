"""Cargo manifests of a scanned app: which package each dependency names.

A dependency's package is its `package = "..."` (in its own entry or in
the `[workspace.dependencies]` entry it inherits), else its key. It is
local, the app's own code, only when its source is a `path` inside the
scanned root, resolved from the manifest that wrote the path. A workspace
above the root (the root is one member of a larger workspace) is read only
to resolve inherited entries.
"""
from __future__ import annotations

import pathlib
import re
import tomllib
from dataclasses import dataclass

KINDS = ("dependencies", "dev-dependencies", "build-dependencies")


@dataclass(frozen=True)
class Dependency:
    key: str      # the name the code imports, before `-` becomes `_`
    package: str  # the package it resolves to
    line: int
    table: str    # e.g. `dependencies` or `target.'cfg(unix)'.dependencies`
    local: bool   # a path dependency inside the scanned root


@dataclass
class Manifest:
    path: pathlib.Path
    rel: str
    text: str
    data: dict

    @property
    def package(self) -> str | None:
        return self.data.get("package", {}).get("name")

    def is_workspace(self) -> bool:
        return "workspace" in self.data


def load(path: pathlib.Path, rel: str) -> Manifest:
    text = path.read_text()
    return Manifest(path, rel, text, tomllib.loads(text))


def key_line(text: str, key: str, table: str) -> int:
    """The line a dependency key is written on: as `key = ...`, `key.x = ...`
    or its own `[table.key]` header. 1 when it cannot be found."""
    k = re.escape(key)
    for pattern in (rf"(?m)^\s*\[{re.escape(table)}\.{k}\]", rf'(?m)^\s*"?{k}"?\s*[.=]'):
        if m := re.search(pattern, text):
            return text.count("\n", 0, m.start()) + 1
    return 1


class Workspaces:
    """Workspace manifests found at or above each scanned manifest."""

    def __init__(self) -> None:
        self.cache: dict[pathlib.Path, Manifest | None] = {}

    def of(self, manifest: Manifest) -> Manifest | None:
        if manifest.is_workspace():
            return manifest
        for parent in manifest.path.parent.parents:
            if parent not in self.cache:
                candidate = parent / "Cargo.toml"
                found = load(candidate, str(candidate)) if candidate.is_file() else None
                self.cache[parent] = found if found and found.is_workspace() else None
            if self.cache[parent]:
                return self.cache[parent]
        return None


def dependencies(manifest: Manifest, workspaces: Workspaces, root: pathlib.Path) -> list[Dependency]:
    """Every dependency the manifest declares, its own `[workspace.dependencies]`
    included, each resolved to its package and its source."""
    workspace = workspaces.of(manifest)
    inherited = workspace.data["workspace"].get("dependencies", {}) if workspace else {}
    tables = [(kind, manifest.data.get(kind, {}), manifest) for kind in KINDS]
    for target, spec in manifest.data.get("target", {}).items():
        tables += [(f"target.'{target}'.{kind}", spec.get(kind, {}), manifest) for kind in KINDS]
    if manifest.is_workspace():
        tables.append(("workspace.dependencies", inherited, manifest))
    out = []
    for table, entries, declaring in tables:
        for key, spec in entries.items():
            entry, base = (spec if isinstance(spec, dict) else {}), declaring
            if entry.get("workspace") is True and workspace:
                parent = inherited.get(key, {})
                entry, base = {**(parent if isinstance(parent, dict) else {}), **entry}, workspace
            out.append(Dependency(key, str(entry.get("package", key)),
                                  key_line(manifest.text, key, table), table,
                                  is_local(entry, base.path.parent, root)))
    return out


def is_local(entry: dict, base: pathlib.Path, root: pathlib.Path) -> bool:
    """A `path` dependency resolving inside the scanned root is the app's own
    code; a git, registry or outside path dependency never is, whatever its name."""
    path = entry.get("path")
    return isinstance(path, str) and "git" not in entry and (base / path).resolve().is_relative_to(root.resolve())
