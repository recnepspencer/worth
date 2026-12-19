"""`__private` and `__derived` are the macros' own plumbing, not app API.

Generated code reaches them; an app naming one, anywhere in its source
(`#[cfg(test)]` items included), depends on internals that change without
notice and can forge what the derive would have checked.
"""
from __future__ import annotations

import re

from worth_app_guard.app import App
from worth_app_guard.source import Finding

INTERNAL = re.compile(r"\b(__private|__derived)\b")


def check(app: App):
    for s in app.sources:
        for m in INTERNAL.finditer(s.sanitized):
            yield Finding(s.path, s.line(m.start()), f"`{m.group(1)}` is macro-internal; use the public API")
