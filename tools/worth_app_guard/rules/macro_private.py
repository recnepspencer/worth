"""`__private` and `__derived` are the macros' own plumbing, not app API.

Generated code reaches them: `__private` paths, the hidden fingerprint
folds (`TypeFingerprint::__derived_new`, `__derived_field`, ..) and the
`__DerivedFieldMarker` trait a codec must implement. An app naming one,
anywhere in its source (`#[cfg(test)]` items included), depends on
internals that change without notice and can forge what the derive would
have checked. Any identifier beginning `__private`, `__derived` or
`__Derived` is refused, as are the `__KeyRecord` and `__Emission` markers; a rename must name the original in its `use`, so
it is refused there.
"""
from __future__ import annotations

import re

from worth_app_guard.app import App
from worth_app_guard.source import Finding

INTERNAL = re.compile(r"\b(__(?:(?:private|derived|Derived)\w*|(?:KeyRecord|Emission|LinkField|LowerRow|unbound|Used|UsedQuestion)\b))")


def check(app: App):
    for s in app.sources:
        for m in re.finditer(r"\b(?:EphemeralAction|act_ephemeral)\b|#\s*\[\s*(?:\w+\s*::\s*)*action\s*\([^\]]*?\bephemeral\b", s.sanitized):
            yield Finding(s.path, s.line(m.start()), "ephemeral actions are platform-only; return identities and read values afterward")
        for m in INTERNAL.finditer(s.sanitized):
            yield Finding(s.path, s.line(m.start()), f"`{m.group(1)}` is macro-internal; use the public API")
