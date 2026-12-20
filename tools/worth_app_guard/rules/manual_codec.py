"""Value codecs come from `#[derive(WorthBinaryValue)]`, never app code.

The derive validates evolution (`since`, `default`) and opaque bounds, and
folds the fingerprint that tags every stored byte and keys every field
reference. Code that writes its own skips all of that:

- an `impl` of `WorthBinaryValue` or `FieldType`, by any name in scope;
- a fingerprint defined by the app: a `FINGERPRINT` or `IDENTITY` constant,
  or a `const`, `static` or `fn` yielding a `TypeFingerprint`, bare or in
  parentheses, such as one delegating to
  `<Other as WorthBinaryValue>::FINGERPRINT`;
- in a file naming `ColumnWriter`, `ColumnReader` or `InlineBytes`, a serde
  byte format (`bincode::`, `postcard::`, `serde_json::`, ...) or a serde
  derive, which would put bytes no fingerprint describes into a column.

Every name is followed through renames and aliases, grouped imports
included; paths may be absolute (`::worth_value::..`) and names raw
(`r#FINGERPRINT`, `as r#Fp`). An `impl` header is read with its delimiters
balanced, so `[u8; 4]`, `[u8; 1 << 2]` or `{ N }` inside its generics never
ends it early. A declared type is read back to the statement declaring it,
however long a comment stands between.

Reading a derived fingerprint (`Reading::FINGERPRINT.wire_tag()`) and
bounding a generic by either trait stay free. `macro-private` refuses the
derive's `__derived_*` plumbing and `__DerivedFieldMarker`.
"""
from __future__ import annotations

import re

from worth_app_guard.app import App
from worth_app_guard.source import Finding

FINGERPRINT_CONSTANT = re.compile(r"\bconst\s+(?:r#)?(FINGERPRINT|IDENTITY)\s*:")
PATH = r"\s*(?:\(\s*)*(?:::\s*)?(?:(?:r#)?\w+\s*::\s*)*(?:r#)?"  # parentheses, then the path
YIELDS = re.compile(r"(?:\b(?:const|static)\s+(?:r#)?\w+\s*:|->)" + PATH + r"\Z")
IMPL = re.compile(r"\bimpl\b")
SERDE_FORMATS = ("bincode", "postcard", "serde_json", "serde_cbor", "ciborium", "rmp_serde",
                 "bcs", "borsh")
DERIVE = re.compile(r"#\s*\[\s*derive\s*\(")
OPENERS = {")": "(", "]": "[", "}": "{"}


def depths(text: str, start: int = 0):
    """Each offset from `start` with its depth inside `()`, `[]`, `{}` and
    `<>`, counted before the character there. `<` and `>` are brackets only
    where nothing or `<>` encloses them: a shift or a comparison
    (`[u8; 1 << 2]`) is written inside `()`, `[]` or `{}`, where they count
    for nothing. The `>` of an arrow (`->`, `=>`) is skipped."""
    stack: list[str] = []
    for i in range(start, len(text)):
        c = text[i]
        if c == ">" and i > start and text[i - 1] in "-=":
            continue
        yield i, len(stack)
        angle = not stack or stack[-1] == "<"
        if c in "([{" or (c == "<" and angle):
            stack.append(c)
        elif c in OPENERS:
            while stack and stack.pop() != OPENERS[c]:
                pass
        elif c == ">" and angle and stack:
            stack.pop()


def balanced_end(text: str, start: int, stop: str) -> int:
    """The first offset from `start` holding a character of `stop` at depth 0."""
    return next((i for i, depth in depths(text, start) if depth == 0 and text[i] in stop),
                len(text))


def declaration_start(code: str, offset: int) -> int:
    """Where the statement holding `offset` starts: just past the last `;`,
    `{` or `}` before it, none of which a declared type's path can hold."""
    return max(code.rfind(c, 0, offset) for c in ";{}") + 1


def implemented_trait(code: str, impl: re.Match[str]) -> tuple[str, int] | None:
    """The last path segment of the trait an `impl .. for` header names,
    with its offset; `None` for an inherent `impl`."""
    header = code[impl.end():balanced_end(code, impl.end(), "{;")]
    generics = re.match(r"\s*<", header)
    start = balanced_end(header, generics.end(), ">") + 1 if generics else 0
    level = dict(depths(header, start))
    for m in re.finditer(r"\bfor\b(?!\s*<)", header[start:]):
        if level[start + m.start()] == 0:
            trait = header[start:start + m.start()].rstrip()
            trait = trait[:trait.index("<")].rstrip() if trait.endswith(">") else trait
            name = re.search(r"(\w+)\Z", trait)
            return (name.group(1), impl.end() + start + name.start(1)) if name else None
    return None


def check(app: App):
    codec, fingerprint = app.names("WorthBinaryValue", "FieldType"), app.names("TypeFingerprint")
    column = app.names("ColumnWriter", "ColumnReader", "InlineBytes")
    formats, derives = app.names(*SERDE_FORMATS), app.names("Serialize", "Deserialize")
    for s in app.sources:
        for impl in IMPL.finditer(s.code):
            trait = implemented_trait(s.code, impl)
            if trait and codec.visible(s, *trait):
                yield Finding(s.path, s.line(trait[1]),
                              f"hand-written `{trait[0]}` impl; derive `WorthBinaryValue`")
        for m in FINGERPRINT_CONSTANT.finditer(s.code):
            yield Finding(s.path, s.line(m.start()),
                          f"`{m.group(1)}` defined by hand; only the derive folds a fingerprint")
        for m in fingerprint.finditer(s, r"\b"):
            yields = YIELDS.search(s.code, declaration_start(s.code, m.start()), m.start())
            if yields and not FINGERPRINT_CONSTANT.match(yields.group()):
                yield Finding(s.path, s.line(m.start()),
                              "a fingerprint built or delegated by hand; derive `WorthBinaryValue`")
        if not column.any(s, 0, len(s.code)):
            continue
        for m in formats.finditer(s, r"\s*::"):
            yield Finding(s.path, s.line(m.start()),
                          f"serde `{m.group('name')}` beside column bytes; "
                          "store values through `WorthBinaryValue`")
        for d in DERIVE.finditer(s.code):
            end = balanced_end(s.code, d.end(), ")")
            for m in derives.finditer(s, "", d.end(), end):
                yield Finding(s.path, s.line(m.start()),
                              f"serde `{m.group('name')}` derive beside column bytes; "
                              "store values through `WorthBinaryValue`")
