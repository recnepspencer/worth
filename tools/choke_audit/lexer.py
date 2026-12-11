"""A Rust tokenizer: comments dropped, literals kept whole, lines exact.

Each token is `(kind, text, line)`, with `kind` one of:

  id   an identifier or keyword (a raw identifier `r#type` is `type`)
  lt   a lifetime or label (`'a`, `'static`)
  str  a string literal of any form: `"..."`, `b"..."`, `c"..."`, raw
       `r#"..."#` / `br"..."` (the text is the whole literal)
  chr  a char or byte literal (`'x'`, `'\\''`, `b'\\x7f'`)
  num  a numeric literal (`0`, `1_000u64`, `1.5e-3`)
  p    punctuation; `::`, `->`, `=>`, `==`, `!=`, `<=`, `>=`, `&&`, `||`,
       `..`, `..=`, `...` and compound assignments are single tokens, while
       `<` and `>` always stand alone so generics nest

Line comments, nested block comments and doc comments are dropped, so no
token is ever read out of prose. `line` is the 1-based line where the token
starts; a literal spanning lines advances the count past it.
"""

from __future__ import annotations

import re

Token = tuple[str, str, int]

_TOKEN = re.compile(r"""
    (?P<ws>\s+)
  | (?P<line>//[^\n]*)
  | (?P<block>/\*)
  | (?P<raw>[bc]?r(?P<hashes>\#*)")
  | (?P<str>[bc]?"(?:[^"\\]|\\.)*")
  | (?P<chr>b?'(?:\\u\{[0-9a-fA-F_]+\}|\\x[0-9a-fA-F]{2}|\\.|[^'\\\n])')
  | (?P<lt>'[^\W\d]\w*)
  | (?P<rawid>r\#[^\W\d]\w*)
  | (?P<id>[^\W\d]\w*)
  | (?P<num>\d[0-9A-Za-z_]*(?:\.(?=\d)[0-9A-Za-z_]+)?(?:(?<=[eE])[+-]\d[0-9_]*)?)
  | (?P<p>::|->|=>|==|!=|<=|>=|&&|\|\||\.\.=|\.\.\.|\.\.|[-+*/%^&|]=|<<=|>>=|[^\s\w])
""", re.VERBOSE | re.DOTALL)


class LexError(ValueError):
    """Source the tokenizer cannot read: an unterminated comment or literal."""


def _block_end(src: str, start: int) -> int:
    """The index just past the block comment opening at `start`, nested."""
    depth, i = 0, start
    while i < len(src):
        if src.startswith("/*", i):
            depth, i = depth + 1, i + 2
        elif src.startswith("*/", i):
            depth, i = depth - 1, i + 2
            if depth == 0:
                return i
        else:
            i += 1
    raise LexError(f"unterminated block comment at offset {start}")


def tokenize(src: str) -> list[Token]:
    out: list[Token] = []
    pos, line, n = 0, 1, len(src)
    while pos < n:
        m = _TOKEN.match(src, pos)
        if m is None:
            raise LexError(f"line {line}: cannot read {src[pos:pos + 12]!r}")
        kind = m.lastgroup
        end = m.end()
        if kind == "hashes":  # the named group inside `raw` wins lastgroup
            kind = "raw"
        if kind == "block":
            end = _block_end(src, pos)
        elif kind == "raw":
            close = src.find('"' + m.group("hashes"), end)
            if close < 0:
                raise LexError(f"line {line}: unterminated raw string")
            end = close + 1 + len(m.group("hashes"))
            out.append(("str", src[pos:end], line))
        elif kind == "rawid":
            out.append(("id", m.group()[2:], line))
        elif kind not in ("ws", "line"):
            out.append((kind, m.group(), line))
        line += src.count("\n", pos, end)
        pos = end
    return out


def matching(tokens: list[Token], i: int) -> int:
    """The index of the bracket closing the one at `i` (`(`, `[` or `{`);
    `len(tokens)` when it never closes."""
    if i >= len(tokens) or tokens[i][1] not in ("(", "[", "{"):
        return len(tokens)
    opener = tokens[i][1]
    closer = {"(": ")", "[": "]", "{": "}"}[opener]
    depth = 0
    for j in range(i, len(tokens)):
        kind, text, _ = tokens[j]
        if kind != "p":
            continue
        if text == opener:
            depth += 1
        elif text == closer:
            depth -= 1
            if depth == 0:
                return j
    return len(tokens)


def angle_end(tokens: list[Token], i: int) -> int:
    """The index of the `>` closing the generic list opened by `<` at `i`.
    `->` and `=>` are single tokens, so they never count as closers."""
    depth = 0
    for j in range(i, len(tokens)):
        kind, text, _ = tokens[j]
        if kind != "p":
            continue
        if text == "<":
            depth += 1
        elif text == ">":
            depth -= 1
            if depth == 0:
                return j
        elif text in (";", "{"):  # `<` was a comparison, not a generic list
            return j
    return len(tokens)
