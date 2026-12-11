"""Offset-preserving Rust source scans used by the guard."""
import functools
import re

RAW_STRING = re.compile(r'b?r(#*)"')


@functools.cache
def sanitize(text: str) -> str:
    """Blank comments and literal contents, keeping every newline and offset.
    Cached: several rules read each file."""
    out, i, n = list(text), 0, len(text)

    def blank(a: int, b: int) -> None:
        for k in range(a, b):
            if out[k] != "\n":
                out[k] = " "

    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            blank(i, j)
            i = j
        elif text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            blank(i, j)
            i = j
        elif (m := RAW_STRING.match(text, i)) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            close = '"' + m.group(1)
            j = text.find(close, m.end())
            j = n if j < 0 else j
            blank(m.end(), j)
            i = j + len(close)
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            blank(i + 1, j)
            i = j + 1
        elif c == "'":
            if text.startswith("\\", i + 1):
                j = text.find("'", i + 2)
                blank(i + 1, j)
                i = j + 1
            elif i + 2 < n and text[i + 2] == "'":
                blank(i + 1, i + 2)
                i += 3
            else:
                i += 1
        else:
            i += 1
    return "".join(out)


def matching(text: str, start: int, open_: str = "{", close: str = "}") -> int:
    """Index of the bracket closing the one at `start`."""
    depth = 0
    for k in range(start, len(text)):
        if text[k] == open_:
            depth += 1
        elif text[k] == close:
            depth -= 1
            if depth == 0:
                return k
    return len(text) - 1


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
