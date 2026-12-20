"""Value codecs come from `#[derive(WorthBinaryValue)]`, never app code.

The derive validates evolution (`since`, `default`) and opaque bounds, and
folds the fingerprint that tags every stored byte and keys every field
reference. Code that writes its own skips all of that:

- an `impl` of `WorthBinaryValue` or `FieldType`, by any name in scope;
- a fingerprint defined by the app: a `FINGERPRINT` or `IDENTITY` constant,
  or a `const`, `static` or `fn` whose declared type holds a
  `TypeFingerprint` anywhere (`Fp`, `(u8, Fp)`, `Option<(u8, Fp)>`,
  `[Fp; 2]`), such as one delegating to
  `<Other as WorthBinaryValue>::FINGERPRINT`. A `fn`'s declared type is
  its own return type, from the first `->` at depth 0 past its parameter
  list to its body, `;` or `where`; a constant's runs from its `:` to its
  `=` or `;`. A callback signature inside either (`fn(..) -> R`,
  `impl Fn(Fp) -> u8`) takes or yields values without declaring one, so
  it stays free (a raw trait too: `impl r#Fn() -> Fp`), as does a
  callback parameter (`f: fn() -> (Fp, u8)`);
- in a file naming `ColumnWriter`, `ColumnReader` or `InlineBytes`, a serde
  byte format (`bincode::`, `postcard::`, `serde_json::`, ...) or a serde
  derive, which would put bytes no fingerprint describes into a column.

A `static FINGERPRINT` is no constant: its declared type decides. A
const generic parameter (`<T, const N: usize>`) declares no item; a
`const` in a macro call or block (`emit!(a, const X: Fp = ..;)`) does.

Every name is followed through renames and aliases, grouped imports
included; paths may be absolute (`::worth_value::..`) and names raw
(`r#FINGERPRINT`, `as r#Fp`), keywords included (`as r#where`, `as
r#for`), which never read as the keyword. An `impl` header is read with its delimiters
balanced, so `[u8; 4]`, `[u8; 1 << 2]` or `{ N }` inside its generics never
ends it early, and a comment of any length inside a declared type is
read past.

Reading a derived fingerprint (`Reading::FINGERPRINT.wire_tag()`) and
bounding a generic by either trait stay free. `macro-private` refuses the
derive's `__derived_*` plumbing and `__DerivedFieldMarker`.
"""
from __future__ import annotations

import re

from worth_app_guard.app import App
from worth_app_guard.source import Finding

KEYWORD = r"(?<!r#)\b"  # a keyword, never the raw identifier `r#where` spelled like one
FINGERPRINT_CONSTANT = re.compile(KEYWORD + r"const\s+(?:r#)?(FINGERPRINT|IDENTITY)\s*:")
CONSTANT_TYPE = re.compile(KEYWORD + r"(const|static)\s+(?:mut\s+)?(?:r#)?(\w+)\s*:")
CALLBACK = re.compile(r"(?:" + KEYWORD + r"fn|(?:\br#)?\b(?:Fn|FnMut|FnOnce))\s*\(")  # traits may be raw
WHERE = re.compile(KEYWORD + r"where\b")
FOR = re.compile(KEYWORD + r"for\b(?!\s*<)")
FN_ITEM = re.compile(KEYWORD + r"fn\s+(?:r#)?\w+")
ARROW = re.compile(r"\s*->")
IMPL = re.compile(KEYWORD + r"impl\b")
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


def generic_parameter(code: str, offset: int) -> bool:
    """Whether the `const` at `offset` opens a const generic parameter
    (`<T, const N: usize>`) rather than an item: read backwards with
    `()`, `[]`, `{}` and `<>` balanced (angles only outside the others, an
    arrow's `>` never), the innermost delimiter around it is a `<`. A
    `(`, `[`, `{`, a `;` outside them or the file's start makes it an item, such as one
    inside a macro call (`emit!(a, const X: Fp = ..;)`); attributes and
    bounds before it (`#[cfg(x)]`, `T: Fn(u8, u8),`) are balanced groups."""
    stack: list[str] = []
    for k in range(offset - 1, -1, -1):
        c = code[k]
        angle = not stack or stack[-1] == ">"
        if c in OPENERS or (c == ">" and angle and code[k - 1:k] not in ("-", "=")):
            stack.append(c)
        elif c == "<" and angle:
            if not stack:
                return True
            stack.pop()
        elif c == ";" and all(s == ">" for s in stack):
            return False  # past the statement or item before it
        elif c in "([{":
            while stack and stack[-1] == ">":
                stack.pop()  # a comparison, never a bracket
            if not stack:
                return False
            stack.pop()
    return False


def constants(code: str):
    """Each `const` or `static` item, its kind, name and where its type
    starts; const generic parameters are no items."""
    return [(m.group(1), m.group(2), m.end()) for m in CONSTANT_TYPE.finditer(code)
            if m.group(1) == "static" or not generic_parameter(code, m.start())]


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


def declared_types(code: str) -> list[tuple[int, int]]:
    """The span of each type a `const`, `static` or `fn` item declares it
    holds or returns (a `const FINGERPRINT` or `IDENTITY` is reported as
    such): from a constant's `:` to its `=` or `;`, and from a `fn`'s
    return type start to its body, `;` or `where`."""
    spans = [(start, balanced_end(code, start, "=;")) for kind, name, start in constants(code)
             if kind == "static" or name not in ("FINGERPRINT", "IDENTITY")]
    for start in return_types(code):
        end = balanced_end(code, start, "{;")
        where = WHERE.search(code, start, end)
        spans.append((start, where.start() if where else end))
    return spans


def callbacks(code: str, start: int, end: int) -> list[tuple[int, int]]:
    """Each callback signature in `code[start:end]`, `fn(..) -> R` or
    `Fn(..) -> R`: its parameters and return type, which end at the first
    `,`, `+` or closer outside them."""
    found = []
    for m in CALLBACK.finditer(code, start, end):
        stop = balanced_end(code, m.end(), ")") + 1
        arrow = ARROW.match(code, stop)
        if arrow:
            stop = next((i for i, depth in depths(code, arrow.end())
                         if depth == 0 and code[i] in ",+;={)]}>"), end)
        found.append((m.start(), min(stop, end)))
    return found


def declared(code: str, spans: list[tuple[int, int]], offset: int) -> bool:
    """Whether the type named at `offset` is part of a declared type, and
    of no callback signature inside it."""
    return any(a <= offset < b and not any(c <= offset < d for c, d in callbacks(code, a, b))
               for a, b in spans)


def implemented_trait(code: str, impl: re.Match[str]) -> tuple[str, int] | None:
    """The last path segment of the trait an `impl .. for` header names,
    with its offset; `None` for an inherent `impl`."""
    header = code[impl.end():balanced_end(code, impl.end(), "{;")]
    generics = re.match(r"\s*<", header)
    start = balanced_end(header, generics.end(), ">") + 1 if generics else 0
    level = dict(depths(header, start))
    for m in FOR.finditer(header[start:]):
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
            if generic_parameter(s.code, m.start()):
                continue
            yield Finding(s.path, s.line(m.start()),
                          f"`{m.group(1)}` defined by hand; only the derive folds a fingerprint")
        spans = declared_types(s.code)
        for m in fingerprint.finditer(s, r"\b"):
            if declared(s.code, spans, m.start()):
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
