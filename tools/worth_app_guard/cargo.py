"""Cargo manifests of a scanned app: which package each dependency names.

A dependency's package is its `package = "..."` (in its own entry or in
the `[workspace.dependencies]` entry it inherits), else its key. Local
packages are the app's own: workspace members, or standalone packages,
whose manifests lie under the scanned root. A workspace above the root
(the root is one member of a larger workspace) is read only to resolve
inherited entries; its other members are not the app's.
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


def members(workspace: Manifest) -> set[pathlib.Path]:
    """The resolved directories a workspace's `members` globs name."""
    base = workspace.path.parent
    dirs = {base} if "package" in workspace.data else set()
    for pattern in workspace.data["workspace"].get("members", []):
        dirs |= {p.resolve() for p in base.glob(pattern) if (p / "Cargo.toml").is_file()}
    return {d.resolve() for d in dirs}


def local_packages(manifests: list[Manifest], workspaces: Workspaces) -> set[str]:
    local = set()
    for m in manifests:
        if not m.package:
            continue
        workspace = workspaces.of(m)
        if workspace is None or m.path.parent.resolve() in members(workspace):
            local.add(m.package)
    return local


def dependencies(manifest: Manifest, workspaces: Workspaces) -> list[Dependency]:
    """Every dependency the manifest declares, its own `[workspace.dependencies]`
    included, each resolved to its package."""
    workspace = workspaces.of(manifest)
    inherited = workspace.data["workspace"].get("dependencies", {}) if workspace else {}
    tables = [(kind, manifest.data.get(kind, {})) for kind in KINDS]
    for target, spec in manifest.data.get("target", {}).items():
        tables += [(f"target.'{target}'.{kind}", spec.get(kind, {})) for kind in KINDS]
    if manifest.is_workspace():
        tables.append(("workspace.dependencies", inherited))
    out = []
    for table, entries in tables:
        for key, spec in entries.items():
            entry = spec if isinstance(spec, dict) else {}
            if entry.get("workspace") is True:
                parent = inherited.get(key, {})
                entry = {**(parent if isinstance(parent, dict) else {}), **entry}
            out.append(Dependency(key, str(entry.get("package", key)),
                                  key_line(manifest.text, key, table), table))
    return out
