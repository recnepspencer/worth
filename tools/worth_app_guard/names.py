"""Which names stand for a WORTH type, and where each one is in scope.

A root name (`ScopeKey`, `Arc`) holds everywhere. A `use .. X as Y` rename
(of a name in scope there, or bound at another file's top level), or a
`type Y = ..` alias whose right side qualifies, binds `Y` where the
binding is written (a rename where its `use` statement stands, never inside
a grouped `{..}` import tree): inside the innermost `{}` block holding it, or, at a
file's top level, through that file and through each `use` naming `Y` in
another file (the block holding that `use`). Bindings are found to a fixed
point, so renames of aliases of renames resolve. A raw identifier is its
plain name (`as r#Fp` binds `Fp`, and `r#Fp` and `Fp` both name it),
except a keyword's, named only raw (`as r#impl`: `r#impl`, never `impl`). A
grouped `self as Y` renames the path segment its group hangs from
(`use std::sync::Arc::{self as Y}` renames `Arc`). An alias's right side
may space its path (`:: a :: X`) and wrap it in parentheses (`((X))`).
"""
from __future__ import annotations

import re
from collections.abc import Callable, Iterator
from dataclasses import dataclass, field

from v2_guard_syntax import impl_ranges
from worth_app_guard.source import Source, enclosing_block

USE = re.compile(r"\buse\b[^;]*;")
RAW = r"(?:r#)?"  # an identifier's raw prefix, never part of the name
RENAME = re.compile(rf"\b(\w+)\s+as\s+{RAW}(\w+)")
TYPE_ALIAS = re.compile(rf"\btype\s+{RAW}(\w+)\b[^=;]*=([^;]*);")
PLAIN_ALIAS = re.compile(rf"\s*(?:\(\s*)*(?:::\s*)?(?:{RAW}\w+\s*::\s*)*{RAW}(?P<name>\w+)"
                         r"\s*(?:<.*>)?\s*(?:\)\s*)*", re.S)
GROUP_PREFIX = re.compile(rf"{RAW}(\w+)\s*::\s*\Z")  # the segment a `{..}` group hangs from
# Named only raw (`as r#impl` binds `impl`, written `r#impl`): plain, each is its keyword.
KEYWORDS = frozenset(
    "abstract as async await become box break const continue do dyn else enum extern false final "
    "fn for gen if impl in let loop macro match mod move mut override priv pub ref return static "
    "struct trait true try type typeof unsafe unsized use virtual where while yield".split())


@dataclass
class Names:
    roots: frozenset[str]
    scopes: dict[str, set[tuple[str, int, int]]] = field(default_factory=dict)
    exported: set[str] = field(default_factory=set)  # bound at some file's top level

    def visible(self, s: Source, name: str, offset: int) -> bool:
        return name in self.roots or any(
            path == s.path and a <= offset <= b for path, a, b in self.scopes.get(name, ()))

    def finditer(self, s: Source, suffix: str = "", start: int = 0, end: int | None = None,
                 ) -> Iterator[re.Match[str]]:
        """Matches of `<name><suffix>` in `s.code[start:end]` whose name is in scope there."""
        names = self.roots | set(self.scopes)
        if not names:
            return
        alt = "|".join(("(?<=r#)" if n in KEYWORDS else "") + re.escape(n) for n in sorted(names))
        pattern = re.compile(rf"\b(?P<name>{alt})\b{suffix}")
        for m in pattern.finditer(s.code, start, len(s.code) if end is None else end):
            if self.visible(s, m.group("name"), m.start()):
                yield m

    def any(self, s: Source, start: int, end: int) -> bool:
        return next(self.finditer(s, "", start, end), None) is not None

    def bind(self, sources: list[Source], s: Source, name: str, offset: int) -> bool:
        """Bind `name` where `s` writes it at `offset`; whether anything was new."""
        if name == "_" or name in self.roots:
            return False
        block = enclosing_block(s.code, offset)
        scopes = {(s.path, *block)} if block else {(s.path, 0, len(s.code))}
        if not block:
            self.exported.add(name)
            imported = re.compile(rf"\b{re.escape(name)}\b(?!\s+as\b)")
            for t in sources:
                for use in USE.finditer(t.code):
                    if t is not s and imported.search(use.group()):
                        inner = enclosing_block(t.code, use.start())
                        scopes.add((t.path, *inner) if inner else (t.path, 0, len(t.code)))
        known = self.scopes.setdefault(name, set())
        new = scopes - known
        known |= new
        return bool(new)


Qualifies = Callable[[Names, Source, int, int], bool]


def plain_alias(names: Names, s: Source, start: int, end: int) -> bool:
    """`type Y = path::X<..>;` with `X` in scope: `Y` is another name for `X`."""
    m = PLAIN_ALIAS.fullmatch(s.code, start, end)
    return bool(m) and names.visible(s, m.group("name"), m.start("name"))


def renamed(code: str, statement: int, m: re.Match[str]) -> tuple[str, int] | None:
    """The name a rename in the `use` at `statement` renames, with its
    offset: `X` of `X as Y`, or of `X::{self as Y}` (the innermost group)."""
    if m.group(1) != "self":
        return m.group(1), m.start(1)
    depth = 0
    for k in range(m.start() - 1, statement - 1, -1):
        if code[k] == "}":
            depth += 1
        elif code[k] == "{" and depth:
            depth -= 1
        elif code[k] == "{":
            prefix = GROUP_PREFIX.search(code, statement, k)
            return (prefix.group(1), prefix.start(1)) if prefix else None
    return None


def resolve(sources: list[Source], roots: frozenset[str], qualifies: Qualifies = plain_alias) -> Names:
    names = Names(roots)
    aliases = []
    for s in sources:
        impls = impl_ranges(s.code, r"\w+")  # associated types such as `Target` are not aliases
        aliases += [(s, m) for m in TYPE_ALIAS.finditer(s.code)
                    if not any(a <= m.start() <= b for a, b in impls)]
    renames = [(s, m, use.start()) for s in sources for use in USE.finditer(s.code)
               for m in RENAME.finditer(s.code, use.start(), use.end())]
    changed = True
    while changed:
        changed = False
        for s, m, statement in renames:  # scoped by the `use`, not by `{..}` inside its tree
            source = renamed(s.code, statement, m)
            if source and (source[0] in names.exported or names.visible(s, *source)):
                changed |= names.bind(sources, s, m.group(2), statement)
        for s, m in aliases:
            if qualifies(names, s, m.start(2), m.end(2)):
                changed |= names.bind(sources, s, m.group(1), m.start(1))
    return names
