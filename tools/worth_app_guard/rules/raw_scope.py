"""Scopes are minted in one place: `ScopeKey::new` appears only in the
manifest's `scopes_module`, so every scope an app grants or keys rows in
is declared, named and reviewable together."""
from __future__ import annotations

import re

from worth_app_guard.app import App, alternation
from worth_app_guard.source import Finding


def check(app: App):
    call = re.compile(rf"\b{alternation(app.names('ScopeKey'))}\s*::\s*new\s*\(")
    home = app.policy.scopes_module
    where = f"`{home}`" if home else "a `scopes_module` the manifest declares"
    for s in app.sources:
        if s.path == home:
            continue
        for m in call.finditer(s.code):
            yield Finding(s.path, s.line(m.start()), f"`ScopeKey::new` outside {where}")
