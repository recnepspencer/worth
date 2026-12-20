"""Value codecs come from `#[derive(WorthBinaryValue)]`, never app code.

The derive validates evolution (`since`, `default`) and opaque bounds, and
folds the fingerprint that tags every stored byte and keys every field
reference. Code that writes its own skips all of that:

- an `impl` of `WorthBinaryValue` or `FieldType`, by any name in scope;
- a fingerprint defined by the app: a `FINGERPRINT` or `IDENTITY` constant,
  or a `const`, `static` or `fn` yielding a `TypeFingerprint`, such as one
  delegating to `<Other as WorthBinaryValue>::FINGERPRINT`;
- in a file naming `ColumnWriter`, `ColumnReader` or `InlineBytes`, a serde
  byte format (`bincode::`, `postcard::`, `serde_json::`, ...) or a serde
  derive, which would put bytes no fingerprint describes into a column.

Reading a derived fingerprint (`Reading::FINGERPRINT.wire_tag()`) and
bounding a generic by either trait stay free. `macro-private` refuses the
derive's `__derived_*` plumbing and `__DerivedFieldMarker`.
"""
from __future__ import annotations

import re

from worth_app_guard.app import App
from worth_app_guard.source import Finding

FINGERPRINT_CONSTANT = re.compile(r"\bconst\s+(FINGERPRINT|IDENTITY)\s*:")
YIELDS = r"(?:\b(?:const|static)\s+\w+\s*:|->)\s*(?:\w+\s*::\s*)*"
SERDE_FORMAT = re.compile(
    r"\b(bincode|postcard|serde_json|serde_cbor|ciborium|rmp_serde|bcs|borsh)\s*::")
SERDE_DERIVE = re.compile(r"#\s*\[\s*derive\s*\([^)]*\b(Serialize|Deserialize)\b")


def check(app: App):
    codec, fingerprint = app.names("WorthBinaryValue", "FieldType"), app.names("TypeFingerprint")
    column = app.names("ColumnWriter", "ColumnReader", "InlineBytes")
    for s in app.sources:
        for m in codec.finditer(s, r"\s*(?:<[^{};]*>)?\s+for\b"):
            header = max(s.code.rfind(c, 0, m.start()) for c in ";{}") + 1
            if re.search(r"\bimpl\b", s.code[header:m.start()]):
                yield Finding(s.path, s.line(m.start()),
                              f"hand-written `{m.group('name')}` impl; derive `WorthBinaryValue`")
        for m in FINGERPRINT_CONSTANT.finditer(s.code):
            yield Finding(s.path, s.line(m.start()),
                          f"`{m.group(1)}` defined by hand; only the derive folds a fingerprint")
        for m in fingerprint.finditer(s, r"\b"):
            yields = re.search(YIELDS + r"\Z", s.code[max(0, m.start() - 120):m.start()])
            if yields and not FINGERPRINT_CONSTANT.match(yields.group()):
                yield Finding(s.path, s.line(m.start()),
                              "a fingerprint built or delegated by hand; derive `WorthBinaryValue`")
        if not column.any(s, 0, len(s.code)):
            continue
        for pattern in (SERDE_FORMAT, SERDE_DERIVE):
            for m in pattern.finditer(s.code):
                yield Finding(s.path, s.line(m.start()),
                              f"serde `{m.group(1)}` beside column bytes; "
                              "store values through `WorthBinaryValue`")
