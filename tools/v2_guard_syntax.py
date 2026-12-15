"""Offset-preserving Rust source scans used by the guard."""
import functools
import re

# Where a comment or a literal can open. A raw string's prefix is never the
# tail of a longer identifier; its hashes are group 1.
OPENER = re.compile(r'//|/\*|(?<!\w)b?r(#*)"|"|\'')
BLOCK_EDGE = re.compile(r"/\*|\*/")
STRING_END = re.compile(r'(?:[^"\\]|\\.)*', re.DOTALL)
NOT_NEWLINE = re.compile(r"[^\n]")


@functools.cache
def sanitize(text: str) -> str:
    """Blank comments and literal contents, keeping every newline and offset.
    Cached: several rules read each file."""
    out: list[str] = []
    n = len(text)
    done = i = 0  # text before `done` is written out; the scan resumes at `i`

    def blank(a: int, b: int) -> None:
        nonlocal done
        out.append(text[done:a])
        out.append(NOT_NEWLINE.sub(" ", text[a:b]))
        done = max(a, b)

    while m := OPENER.search(text, i):
        a, opener = m.span()[0], m.group()
        if opener == "//":
            i = text.find("\n", a)
            i = n if i < 0 else i
            blank(a, i)
        elif opener == "/*":
            depth, i = 1, a + 2
            while depth:
                edge = BLOCK_EDGE.search(text, i)
                if edge is None:
                    i = n
                    break
                depth += 1 if edge.group() == "/*" else -1
                i = edge.end()
            blank(a, i)
        elif opener == '"':
            i = STRING_END.match(text, a + 1).end()
            blank(a + 1, i)
            i += 1
        elif opener == "'":
            if text.startswith("\\", a + 1):
                i = text.find("'", a + 2)
                i = n if i < 0 else i
                blank(a + 1, i)
                i += 1
            elif text.startswith("'", a + 2):
                blank(a + 1, a + 2)
                i = a + 3
            else:
                i = a + 1
        else:
            close = '"' + m.group(1)
            i = text.find(close, m.end())
            i = n if i < 0 else i
            blank(m.end(), i)
            i += len(close)
    out.append(text[done:])
    return "".join(out)


@functools.cache
def brackets(open_: str, close: str) -> re.Pattern[str]:
    return re.compile("[" + re.escape(open_ + close) + "]")


def matching(text: str, start: int, open_: str = "{", close: str = "}") -> int:
    """Index of the bracket closing the one at `start`."""
    depth = 0
    for m in brackets(open_, close).finditer(text, start):
        if m.group() == open_:
            depth += 1
        else:
            depth -= 1
            if depth == 0:
                return m.start()
    return len(text) - 1


def impl_ranges(code: str, ty: str) -> list[tuple[int, int]]:
    ranges = []
    for m in re.finditer(r"\bimpl\b[^{;]*?\b" + ty + r"\b[^{;]*\{", code):
        ranges.append((m.start(), matching(code, m.end() - 1)))
    return ranges


def split_top(text: str) -> list[str]:
    """Split a bracket body on its top-level commas."""
    parts, depth, cur, k = [], 0, [], 0
    while k < len(text):
        c = text[k]
        if text.startswith("->", k):
            cur.append("->")
            k += 2
            continue
        if c in "([{<":
            depth += 1
        elif c in ")]}>":
            depth -= 1
        if c == "," and depth == 0:
            parts.append("".join(cur))
            cur = []
        else:
            cur.append(c)
        k += 1
    parts.append("".join(cur))
    return [p.strip() for p in parts if p.strip()]


def angle_end(text: str, start: int) -> int:
    depth, k = 0, start
    while k < len(text):
        if text.startswith("->", k):
            k += 2
            continue
        if text[k] == "<":
            depth += 1
        elif text[k] == ">":
            depth -= 1
            if depth == 0:
                return k
        k += 1
    return len(text) - 1


class Fn:
    def __init__(self, code: str, m: re.Match[str]):
        k = m.end()
        while k < len(code) and code[k].isspace():
            k += 1
        self.generics: list[str] = []
        if code.startswith("<", k):
            end = angle_end(code, k)
            self.generics = split_top(code[k + 1:end])
            k = end + 1
        open_paren = code.index("(", k)
        close_paren = matching(code, open_paren, "(", ")")
        self.params = split_top(code[open_paren + 1:close_paren])
        self.args = [p for p in self.params if not re.fullmatch(r"&?\s*('\w+\s+)?(mut\s+)?self(\s*:.*)?", p, re.S)]
        brace = semi = len(code)
        b = code.find("{", close_paren)
        s = code.find(";", close_paren)
        brace = b if b >= 0 else brace
        semi = s if s >= 0 else semi
        self.body = None if semi < brace else (brace, matching(code, brace))
        self.name = m.group("name")
        self.start = m.start()

    def body_lines(self, code: str) -> int:
        if self.body is None:
            return 0
        a, b = self.body
        return max(code.count("\n", a, b) - 1, 0)

    def type_generic(self) -> bool:
        return any(not g.startswith("'") for g in self.generics) or any("impl " in p for p in self.args)


def line_of(text: str, offset: int) -> int:
    return text.count("\n", 0, offset) + 1


def marked(raw: str, offset: int, marker: str) -> bool:
    """Whether the item line or the comment/attribute block directly above it carries the marker."""
    lines = raw[:offset].split("\n")
    if marker in lines[-1]:
        return True
    for line in reversed(lines[:-1]):
        stripped = line.strip()
        if marker in stripped:
            return True
        attribute = stripped.startswith(("#[", "#![")) or stripped.endswith((",", "(")) or stripped == ")]"
        if not (stripped.startswith("//") or attribute):
            return False
    return False
