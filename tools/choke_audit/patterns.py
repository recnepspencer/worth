"""Whether a path written in Rust sits in a pattern (matched) or an
expression (built), from tokens alone.

The path's element is grown outward through every enclosing `(`, `[` and
struct `{` (one opened right after a type name, as in `Row { f: .. }`),
because a tuple, slice, tuple-struct or struct pattern nests exactly like
the matching expression would. The first enclosing bracket that is none of
those is the context:

  - `matches!(scrutinee, PATTERN)`: a pattern past its first top-level comma;
  - a block, a match body or the top of the file: walking back from the
    element over pattern tokens, `let` or `for` make it a pattern, while
    `=`, `=>`, an operator or an expression keyword (`if`, `return`, ..)
    make it an expression; at an arm or statement boundary, walking forward
    over pattern tokens, `=>` makes it a pattern, and so does an `if` that
    is a guard (an `=>` follows it at its own level).

So `take(X, if c { 1 } else { 2 })` and `(X, if ..)` are built (the guard-
looking `if` sits inside the element, not after it), while
`matches!(x, Some(X))` and `Row { f: X, .. } =>` are matched.
"""

from __future__ import annotations

from lexer import matching

OPEN = {")": "(", "]": "[", "}": "{"}
# Pattern-only keywords and punctuation a pattern may contain at its own level.
PATTERN_WORDS = frozenset({"ref", "mut", "_", "box"})
PATTERN_PUNCT = frozenset({"|", "::", "&", "@", "..", "..=", "-"})
EXPRESSION_WORDS = frozenset({"if", "while", "match", "return", "break", "else", "in", "move", "as",
                              "loop", "unsafe", "async", "await", "continue", "yield", "fn"})
BLOCK_LEADERS = frozenset({"match", "if", "while", "for", "in", "else", "loop", "unsafe", "async", "move"})


def opener_of(tokens, close: int) -> int:
    """The index of the bracket opening the one closing at `close`; -1 if none."""
    want, depth = OPEN[tokens[close][1]], 0
    for k in range(close, -1, -1):
        kind, text, _ = tokens[k]
        if kind != "p":
            continue
        if text == tokens[close][1]:
            depth += 1
        elif text == want:
            depth -= 1
            if depth == 0:
                return k
    return -1


def enclosing(tokens, i: int) -> int:
    """The index of the innermost bracket enclosing token `i`; -1 at top level."""
    k = i - 1
    while k >= 0:
        kind, text, _ = tokens[k]
        if kind == "p" and text in OPEN:
            k = opener_of(tokens, k) - 1
            continue
        if kind == "p" and text in ("(", "[", "{"):
            return k
        k -= 1
    return -1


def struct_brace(tokens, k: int) -> bool:
    """Whether the `{` at `k` opens a struct literal or pattern (`Row {`)."""
    if k < 1 or tokens[k - 1][0] != "id":
        return False
    name = tokens[k - 1][1]
    if not (name[:1].isupper() or name == "Self"):
        return False
    j = k - 2  # past the whole path: `match module::LIMIT {` is a block
    while j >= 1 and tokens[j][1] == "::" and tokens[j - 1][0] == "id":
        j -= 2
    return j < 0 or tokens[j][1] not in BLOCK_LEADERS


def pattern_token(tok) -> bool:
    kind, text, _ = tok
    if kind == "id":
        return text in PATTERN_WORDS or (text not in EXPRESSION_WORDS and text not in ("let", "for"))
    return kind in ("num", "str", "chr", "lt") or text in PATTERN_PUNCT


def in_pattern(tokens, start: int, end: int) -> bool:
    """Whether the path `tokens[start:end]` is matched rather than built."""
    return pattern_context(tokens, start, end) is not None


def pattern_context(tokens, start: int, end: int) -> str | None:
    """Where `tokens[start:end]` is matched: `"arm"` in a match arm's or a
    `matches!` pattern, `"let"` in a `let` or `for` pattern, `None` where
    it is built."""
    root_start, root_end, k = start, end, enclosing(tokens, start)
    while k >= 0:
        text = tokens[k][1]
        if text == "(" and k >= 2 and [t[1] for t in tokens[k - 2:k]] == ["matches", "!"]:
            commas, j = 0, k + 1
            while j < root_start:
                if tokens[j][1] in ("(", "[", "{"):
                    j = matching(tokens, j)
                elif tokens[j][1] == ",":
                    commas += 1
                elif commas and tokens[j][1] == "if" and tokens[j][0] == "id":
                    return None  # the element is in the guard, an expression
                j += 1
            return "arm" if commas else None
        if text in ("(", "[") or text == "{" and struct_brace(tokens, k):
            root_start, root_end = k, matching(tokens, k) + 1
            k = enclosing(tokens, k)
            continue
        break
    lo = k + 1
    j = root_start - 1
    while j >= lo:
        kind, text, _ = tokens[j]
        if kind == "p" and (text in (")", "]") or text == "}" and struct_brace(tokens, opener_of(tokens, j))):
            j = opener_of(tokens, j) - 1
            j -= tokens[j][1] == "#" if j >= 0 and text == "]" else 0  # an attribute on the arm
            continue
        if text in ("let", "for") and kind == "id":
            return "let"
        if kind == "p" and text in (",", ";", "{", "}"):
            break
        if not pattern_token(tokens[j]):
            return None
        j -= 1
    j = root_end
    while j < len(tokens):
        kind, text, _ = tokens[j]
        if kind == "p" and (text in ("(", "[") or text == "{" and struct_brace(tokens, j)):
            j = matching(tokens, j) + 1
            continue
        if text == "=>":
            return "arm"
        if text == "if" and kind == "id":
            return "arm" if guard_then_arm(tokens, j + 1) else None
        if not pattern_token(tokens[j]):
            return None
        j += 1
    return None


def guard_then_arm(tokens, j: int) -> bool:
    """Whether the `if` before `j` is a match guard: `=>` follows at its own
    level before any `,`, `;` or `}` ends the expression."""
    while j < len(tokens):
        kind, text, _ = tokens[j]
        if kind == "p" and text in ("(", "[", "{"):
            j = matching(tokens, j) + 1
            continue
        if text == "=>":
            return True
        if kind == "p" and text in (",", ";", "}"):
            return False
        j += 1
    return False
