"""The app's Clippy config carries the WORTH app policy, and the lint is denied.

Active only when the manifest names `clippy_toml`. Clippy reads the nearest
`clippy.toml` or `.clippy.toml` at or above each package, so the declared file
must be one Cargo discovers: so named, beside the root's workspace manifest
(or a standalone package's). Every package under the root must discover a
config under the root. That file, and every other config under the root (a
nested one shadows the workspace's), must list every `disallowed-methods` path
of `tools/clippy-worth-app.toml`. Every Cargo workspace and package under the
root must leave `clippy::disallowed_methods` at `deny` (or `forbid`), set
directly or inherited with `[lints] workspace = true`.
"""
from __future__ import annotations

import pathlib
import tomllib

from worth_app_guard.app import App
from worth_app_guard.scan import CLIPPY_CONFIGS
from worth_app_guard.source import Finding

POLICY = pathlib.Path(__file__).resolve().parents[2] / "clippy-worth-app.toml"
DENIED = ("deny", "forbid")


def paths(config: dict) -> set[str]:
    return {e["path"] if isinstance(e, dict) else e for e in config.get("disallowed-methods", [])}


def level(lints: dict) -> str | None:
    value = lints.get("clippy", {}).get("disallowed_methods")
    return value.get("level") if isinstance(value, dict) else value


def roots(app: App) -> set[pathlib.PurePosixPath]:
    """Directories whose config every package beneath discovers: workspace
    roots under the scanned root, else standalone packages."""
    out = set()
    for m in app.manifests:
        workspace = app.workspaces.of(m)
        if m.is_workspace() or workspace is None or not workspace.path.is_relative_to(app.root):
            out.add(pathlib.PurePosixPath(m.rel).parent)
    return out


def discovered(app: App, package: str) -> bool:
    """Whether a config under the root sits at or above the package directory."""
    configs = {pathlib.PurePosixPath(c).parent for c in app.clippy_configs}
    here = pathlib.PurePosixPath(package).parent
    return any(d in configs for d in (here, *here.parents))


def config_findings(app: App):
    declared = pathlib.PurePosixPath(app.policy.clippy_toml)
    if declared.name not in CLIPPY_CONFIGS or declared.parent not in roots(app):
        yield Finding(declared.as_posix(), 1, "Clippy never discovers this file; declare the "
                                              "`clippy.toml` beside the workspace root's Cargo.toml")
    required = paths(tomllib.loads(POLICY.read_text()))
    for rel in sorted({declared.as_posix(), *app.clippy_configs}):
        try:
            missing = required - paths(tomllib.loads((app.root / rel).read_text()))
        except tomllib.TOMLDecodeError as e:
            yield Finding(rel, 1, f"cannot parse: {e}")
            continue
        for name in sorted(missing):
            yield Finding(rel, 1, f"`disallowed-methods` lacks `{name}` from tools/clippy-worth-app.toml")


def check(app: App):
    if app.policy.clippy_toml is None:
        return
    yield from config_findings(app)
    for m in app.manifests:
        if m.is_workspace() and level(m.data["workspace"].get("lints", {})) not in DENIED:
            yield Finding(m.rel, 1, "[workspace.lints.clippy] must set disallowed_methods = \"deny\"")
        if not m.package:
            continue
        if not discovered(app, m.rel):
            yield Finding(m.rel, 1, f"package {m.package} discovers no clippy.toml under the root")
        lints = m.data.get("lints", {})
        workspace = app.workspaces.of(m)
        if lints.get("workspace") is True and workspace:
            lints = workspace.data["workspace"].get("lints", {})
        if level(lints) not in DENIED:
            yield Finding(m.rel, 1, f"package {m.package} does not deny clippy::disallowed_methods; "
                                    "inherit it with `[lints] workspace = true`")
