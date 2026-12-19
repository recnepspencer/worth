"""The app's Clippy config carries the WORTH app policy, and the lint is denied.

Active only when the manifest names `clippy_toml`. Then that file, and every
other `clippy.toml` or `.clippy.toml` under the root (Clippy reads the nearest
one, so a nested file shadows the workspace's), must list every
`disallowed-methods` path of `tools/clippy-worth-app.toml`; every Cargo
workspace and package under the root must leave `clippy::disallowed_methods`
at `deny` (or `forbid`), set directly or inherited with `[lints] workspace = true`.
"""
from __future__ import annotations

import pathlib
import tomllib

from worth_app_guard.app import App
from worth_app_guard.source import Finding

POLICY = pathlib.Path(__file__).resolve().parents[2] / "clippy-worth-app.toml"
DENIED = ("deny", "forbid")


def paths(config: dict) -> set[str]:
    return {e["path"] if isinstance(e, dict) else e for e in config.get("disallowed-methods", [])}


def level(lints: dict) -> str | None:
    value = lints.get("clippy", {}).get("disallowed_methods")
    return value.get("level") if isinstance(value, dict) else value


def check(app: App):
    if app.policy.clippy_toml is None:
        return
    required = paths(tomllib.loads(POLICY.read_text()))
    for rel in sorted({app.policy.clippy_toml, *app.clippy_configs}):
        try:
            missing = required - paths(tomllib.loads((app.root / rel).read_text()))
        except tomllib.TOMLDecodeError as e:
            yield Finding(rel, 1, f"cannot parse: {e}")
            continue
        for name in sorted(missing):
            yield Finding(rel, 1, f"`disallowed-methods` lacks `{name}` from tools/clippy-worth-app.toml")
    for m in app.manifests:
        if m.is_workspace() and level(m.data["workspace"].get("lints", {})) not in DENIED:
            yield Finding(m.rel, 1, "[workspace.lints.clippy] must set disallowed_methods = \"deny\"")
        if not m.package:
            continue
        lints = m.data.get("lints", {})
        workspace = app.workspaces.of(m)
        if lints.get("workspace") is True and workspace:
            lints = workspace.data["workspace"].get("lints", {})
        if level(lints) not in DENIED:
            yield Finding(m.rel, 1, f"package {m.package} does not deny clippy::disallowed_methods; "
                                    "inherit it with `[lints] workspace = true`")
