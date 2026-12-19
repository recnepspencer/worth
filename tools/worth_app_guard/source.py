"""One Rust file seen three ways, every view offset-aligned with the raw text.

`raw` is the file as written, so a rule can read a justification comment.
`sanitized` blanks comments and literal contents (`v2_guard_syntax.sanitize`).
`code` is `sanitized` with every `#[cfg(test)]` item blanked too: the
production code most rules judge. Newlines survive in every view, so an
offset found in one names the same line in the others.
"""
from __future__ import annotations

import re
from dataclasses import dataclass, field

from v2_guard_syntax import line_of, matching, sanitize

CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
INNER_CFG_TEST = re.compile(r"#\s*!\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
ATTRIBUTE = re.compile(r"\s*#\s*!?\s*\[")
TEST_MODULE = re.compile(r"\bmod\s+(\w+)\s*;")
INLINE_MODULE = re.compile(r"\bmod\s+(\w+)\s*$")
NOT_NEWLINE = re.compile(r"[^\n]")


@dataclass(frozen=True)
class Finding:
    """What a rule reports; the runner adds the rule's name."""
    path: str
    line: int
    message: str
    severity: str = "error"


ITEM_KEYWORD = re.compile(
    r"\s*(?:pub\s*(?:\([^)]*\))?\s*)?(?:fn|struct|enum|union|impl|mod|use|const|static|trait|type"
    r"|extern|unsafe|async|macro_rules|let|default)\b")
OPENERS, CLOSERS = "([{", ")]}"


def enclosing_block(code: str, offset: int) -> tuple[int, int] | None:
    """The `{`..`}` offsets of the innermost brace block holding `offset`."""
    depth = 0
    for k in range(offset - 1, -1, -1):
        if code[k] == "}":
            depth += 1
        elif code[k] == "{":
            if depth == 0:
                return k, matching(code, k)
            depth -= 1
    return None


def item_end(code: str, start: int) -> int:
    """The offset just past the one attributed thing starting at `start`.

    An item or statement ends after its depth-0 `;`, or after its first
    depth-0 brace block. Anything else (a field, variant, arm or argument)
    ends after its depth-0 `,`, angle brackets counted so `Map<K, V>` stays
    whole. Either stops before a closer of the enclosing block.
    """
    item = ITEM_KEYWORD.match(code, start)
    angles = not item
    depth, k = 0, start
    while k < len(code):
        c = code[k]
        if c in OPENERS or (angles and c == "<"):
            if c == "{" and depth == 0 and (item or not code[start:k].strip()):
                return matching(code, k) + 1
            depth += 1
        elif c in CLOSERS or (angles and c == ">" and code[k - 1] not in "-="):
            if depth == 0:
                return k
            depth -= 1
        elif depth == 0 and (c == ";" or (c == "," and not item)):
            return k + 1
        k += 1
    return len(code)


def blank(code: str, spans: list[tuple[int, int]]) -> str:
    out, done = [], 0
    for a, b in sorted(spans):
        if b > done:
            a = max(a, done)
            out += [code[done:a], NOT_NEWLINE.sub(" ", code[a:b])]
            done = b
    out.append(code[done:])
    return "".join(out)


def inline_path(code: str, offset: int) -> list[str]:
    """The inline modules (`mod a { mod b { .. } }`) holding `offset`, outermost first."""
    names = []
    while block := enclosing_block(code, offset):
        if named := INLINE_MODULE.search(code, 0, block[0]):
            names.append(named.group(1))
        offset = block[0]
    return names[::-1]


def strip_tests(code: str) -> tuple[str, list[tuple[str, ...]]]:
    """Blank every `#[cfg(test)]` item of sanitized `code`, and every block
    an inner `#![cfg(test)]` opens (the whole file at depth 0). Name the
    modules declared out of line under `#[cfg(test)] mod name;`, each as its
    path of inline modules ending in its name."""
    spans, modules = [], []
    for m in INNER_CFG_TEST.finditer(code):
        block = enclosing_block(code, m.start())
        spans.append((block[0], block[1] + 1) if block else (0, len(code)))
    k = 0
    while m := CFG_TEST.search(code, k):
        item = m.end()
        while a := ATTRIBUTE.match(code, item):
            item = matching(code, a.end() - 1, "[", "]") + 1
        end = item_end(code, item)
        if declared := TEST_MODULE.match(code[item:end].strip()):
            modules.append((*inline_path(code, m.start()), declared.group(1)))
        spans.append((m.start(), end))
        k = end
    return blank(code, spans), modules


@dataclass
class Source:
    path: str  # relative to the scanned root, `/`-separated
    raw: str
    sanitized: str = field(init=False)
    code: str = field(init=False)
    test_modules: list[tuple[str, ...]] = field(init=False)

    def __post_init__(self) -> None:
        self.sanitized = sanitize(self.raw)
        self.code, self.test_modules = strip_tests(self.sanitized)

    def line(self, offset: int) -> int:
        return line_of(self.raw, offset)

    def in_comment(self, offset: int) -> bool:
        """Whether `offset` lies in a comment: blanked by sanitize, yet outside
        every string literal (sanitize keeps string delimiters, so an even
        count of `"` before it means no literal is open)."""
        return (self.sanitized[offset] == " " != self.raw[offset]
                and self.sanitized.count('"', 0, offset) % 2 == 0)

    def comment_marker(self, line: int, marker: re.Pattern[str]) -> bool:
        """Whether 1-based `line` carries `marker` inside a `//` comment."""
        start = 0
        for _ in range(line - 1):
            start = self.raw.index("\n", start) + 1
        end = self.raw.find("\n", start)
        end = len(self.raw) if end < 0 else end
        for m in marker.finditer(self.raw, start, end):
            if self.in_comment(m.start()):
                return True
        return False
