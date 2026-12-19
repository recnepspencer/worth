"""Scopes are minted in one place: `ScopeKey::new` appears only in the
manifest's `scopes_module`, so every scope an app grants or keys rows in
is declared, named and reviewable together."""
from __future__ import annotations

from worth_app_guard.app import App
from worth_app_guard.source import Finding


def check(app: App):
    scope_key = app.names("ScopeKey")
    home = app.policy.scopes_module
    where = f"`{home}`" if home else "a `scopes_module` the manifest declares"
    for s in app.sources:
        if s.path == home:
            continue
        for m in scope_key.finditer(s, r"\s*::\s*new\s*\("):
            yield Finding(s.path, s.line(m.start()), f"`ScopeKey::new` outside {where}")
