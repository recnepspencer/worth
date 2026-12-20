"""Value codecs come from `#[derive(WorthBinaryValue)]`, never app code.

The derive validates evolution (`since`, `default`) and opaque bounds and
folds the fingerprint that tags every stored byte. Rust keeps the
fingerprint's constructors hidden, and `macro-private` refuses the
derive's `__derived_*` folds and `__DerivedFieldMarker`. What is left to
an app is a hand-written `impl` of `WorthBinaryValue` or `FieldType`, by
any name a `use .. as` gives it, such as one whose `FINGERPRINT`
delegates to another type's. Bounding a generic by either trait and
reading a derived fingerprint stay free.
"""
from __future__ import annotations

import re

from v2_guard_syntax import angle_end
from worth_app_guard.app import App
from worth_app_guard.source import Finding

IMPL = re.compile(r"\bimpl\b\s*")
TRAIT_FOR = re.compile(r"\s*(?:::)?(?:\w+\s*::\s*)*(\w+)\s+for\b")


def check(app: App):
    codec = app.names("WorthBinaryValue", "FieldType")
    for s in app.sources:
        for impl in IMPL.finditer(s.code):
            start = impl.end()
            if s.code.startswith("<", start):  # the impl's own generics
                start = angle_end(s.code, start) + 1
            trait = TRAIT_FOR.match(s.code, start)
            if trait and codec.visible(s, trait.group(1), trait.start(1)):
                yield Finding(s.path, s.line(trait.start(1)),
                              f"hand-written `{trait.group(1)}` impl; derive `WorthBinaryValue`")
