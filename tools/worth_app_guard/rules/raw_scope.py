"""Raw storage keys belong to the platform, including in scope declarations."""
from __future__ import annotations

from worth_app_guard.app import App
from worth_app_guard.source import Finding


def check(app: App):
    scope_key = app.names("ScopeKey")
    for s in app.sources:
        for m in scope_key.finditer(s, r"\s*::\s*__from_raw_storage\b"):
            yield Finding(s.path, s.line(m.start()), "use ScopeKey::DEFAULT, named or derived")
