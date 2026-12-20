"""Value codecs come from `#[derive(WorthBinaryValue)]`, never app code.

The derive validates evolution (`since`, `default`) and opaque bounds, and
folds the fingerprint that tags every stored byte and keys every field
reference. Code that writes its own skips all of that:

- an `impl` of `WorthBinaryValue` or `FieldType`, by any name in scope;
- a fingerprint defined by the app: a `FINGERPRINT` or `IDENTITY` constant,
  or a `const`, `static` or `fn` yielding a `TypeFingerprint`, bare or in
  parentheses (`-> (Fp, u8)`), such as one delegating to
  `<Other as WorthBinaryValue>::FINGERPRINT`. A `fn` yields only through
  its own return type, after the first `->` at depth 0 past its parameter
  list, so a callback parameter returning one (`f: fn() -> (Fp, u8)`)
  stays free;
- in a file naming `ColumnWriter`, `ColumnReader` or `InlineBytes`, a serde
  byte format (`bincode::`, `postcard::`, `serde_json::`, ...) or a serde
  derive, which would put bytes no fingerprint describes into a column.

Every name is followed through renames and aliases, grouped imports
included; paths may be absolute (`::worth_value::..`) and names raw
(`r#FINGERPRINT`, `as r#Fp`). An `impl` header is read with its delimiters
balanced, so `[u8; 4]`, `[u8; 1 << 2]` or `{ N }` inside its generics never
ends it early. A declared type is read back to the `const`, `static` or
`->` declaring it, however long a comment stands between.

Reading a derived fingerprint (`Reading::FINGERPRINT.wire_tag()`) and
bounding a generic by either trait stay free. `macro-private` refuses the
derive's `__derived_*` plumbing and `__DerivedFieldMarker`.
"""
from __future__ import annotations

import bisect
import re

from worth_app_guard.app import App
from worth_app_guard.source import Finding

FINGERPRINT_CONSTANT = re.compile(r"\bconst\s+(?:r#)?(FINGERPRINT|IDENTITY)\s*:")
PATH = r"\s*(?:\(\s*)*(?:::\s*)?(?:(?:r#)?\w+\s*::\s*)*(?:r#)?"  # parentheses, then the path
DECLARED = re.compile(r"\b(?:const|static)\s+(?:r#)?\w+\s*:" + PATH + r"\Z")
TYPED = re.compile(PATH + r"\Z")  # what stands between a return arrow and its type's name
FN_ITEM = re.compile(r"\bfn\s+(?:r#)?\w+")
ARROW = re.compile(r"\s*->")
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


def return_types(code: str) -> list[int]:
    """Where the return type of each `fn` item starts, ascending: just past
    the first `->` after its parameter list, both at depth 0."""
    starts = []
    for item in FN_ITEM.finditer(code):
        opened = next((i for i, depth in depths(code, item.end())
                       if depth == 0 and code[i] in "({;"), None)
        if opened is None or code[opened] != "(":
            continue
        arrow = ARROW.match(code, balanced_end(code, opened + 1, ")") + 1)
        if arrow:
            starts.append(arrow.end())
    return starts


def yields(code: str, returns: list[int], offset: int) -> bool:
    """Whether the type named at `offset` is what a `const`, `static` or
    `fn` item declares it holds or returns (a `FINGERPRINT` or `IDENTITY`
    constant is reported as such)."""
    declared = DECLARED.search(code, declaration_start(code, offset), offset)
    if declared:
        return not FINGERPRINT_CONSTANT.match(declared.group())
    before = bisect.bisect_right(returns, offset)
    return before > 0 and bool(TYPED.match(code, returns[before - 1], offset))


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
        returns = return_types(s.code)
        for m in fingerprint.finditer(s, r"\b"):
            if yields(s.code, returns, m.start()):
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
