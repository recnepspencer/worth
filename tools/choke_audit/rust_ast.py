"""Structured items and calls of one Rust source file, from its tokens.

This is a syntactic extractor, not a resolver: it knows where every `mod`,
`impl`, `trait`, `struct`, `enum`, `fn` and `use` is, with its exact lines,
visibility and owning type, and every call written in a function body with
its argument tokens. It never knows which function a call resolves to: a
method call `x.sync()` is recorded as "a call of something named `sync`".
Items under `#[cfg(test)]` are dropped, so every result is production code.
"""

from __future__ import annotations

from dataclasses import dataclass, field

from lexer import Token, angle_end, matching, tokenize

KEYWORDS = frozenset("""
as async await break const continue crate dyn else enum extern false fn for if impl in let loop
match mod move mut pub ref return self Self static struct super trait true type unsafe use where
while yield box""".split())
STUB_BODIES = frozenset({("Ok", "(", "true", ")"), ("Ok", "(", "false", ")"), ("true",), ("false",)})


@dataclass
class Call:
    kind: str                 # "fn" (bare or path call), "method" or "macro"
    name: str                 # the last path segment or the method name
    path: tuple[str, ...]     # path segments for "fn" (`Type::new` -> Type, new)
    receiver: str | None      # for "method": the identifier right before `.`
    args: list[tuple[str, ...]]
    line: int
    index: int                # token index of `name`


@dataclass
class Fn:
    name: str
    vis: str
    module: tuple[str, ...]
    owner: str | None         # the impl's or trait's type
    trait: str | None         # the trait an impl implements, or the trait declaring it
    line: int
    end_line: int
    is_method: bool
    n_params: int
    span: tuple[int, int]     # token index range of the body, braces excluded
    calls: list[Call] = field(default_factory=list)
    idents: frozenset[str] = frozenset()
    stub: str | None = None   # the constant a constant-only body returns
    sig: frozenset[str] = frozenset()  # identifiers of the parameters and return type

    @property
    def qual(self) -> str:
        return f"{self.owner}::{self.name}" if self.owner else self.name


@dataclass
class TypeDef:
    kind: str                 # struct, enum, trait, union, type, const, static
    name: str
    vis: str
    module: tuple[str, ...]
    line: int
    end_line: int
    fields: list[tuple[str, str, str]] = field(default_factory=list)  # (name, vis, type text)


@dataclass
class Use:
    path: tuple[str, ...]
    vis: str
    module: tuple[str, ...]
    line: int


@dataclass
class Impl:
    owner: str
    trait: str | None
    module: tuple[str, ...]
    line: int


@dataclass
class SourceFile:
    tokens: list[Token]
    fns: list[Fn] = field(default_factory=list)
    types: list[TypeDef] = field(default_factory=list)
    uses: list[Use] = field(default_factory=list)
    impls: list[Impl] = field(default_factory=list)
    skipped: list[tuple[int, int]] = field(default_factory=list)  # cfg(test) token ranges

    def live(self, i: int) -> bool:
        """Whether token `i` is production code (outside every cfg(test) item)."""
        return not any(a <= i <= b for a, b in self.skipped)

    def enclosing(self, i: int) -> Fn | None:
        """The innermost function whose body holds token `i`."""
        best = None
        for f in self.fns:
            if f.span[0] <= i < f.span[1] and (best is None or f.span[0] >= best.span[0]):
                best = f
        return best


def parse(src: str, module: tuple[str, ...] = ()) -> SourceFile:
    out = SourceFile(tokenize(src))
    _Parser(out).items(0, len(out.tokens), module, None, None)
    return out


def split_args(tokens: list[Token], open_i: int, close_i: int) -> list[tuple[str, ...]]:
    """The top-level comma-separated arguments between two brackets."""
    args, cur, depth, i = [], [], 0, open_i + 1
    while i < close_i:
        kind, text, _ = tokens[i]
        if kind == "p" and text in "([{":
            depth += 1
        elif kind == "p" and text in ")]}":
            depth -= 1
        elif kind == "p" and text == "::" and i + 1 < close_i and tokens[i + 1][1] == "<":
            end = angle_end(tokens, i + 1)
            cur.extend(t[1] for t in tokens[i:end + 1])
            i = end + 1
            continue
        if kind == "p" and text == "," and depth == 0:
            args.append(tuple(cur))
            cur = []
        else:
            cur.append(text)
        i += 1
    if cur:
        args.append(tuple(cur))
    return args


class _Parser:
    def __init__(self, out: SourceFile):
        self.out, self.t = out, out.tokens

    def text(self, i: int) -> str:
        return self.t[i][1] if i < len(self.t) else ""

    def kind(self, i: int) -> str:
        return self.t[i][0] if i < len(self.t) else ""

    def line(self, i: int) -> int:
        return self.t[min(i, len(self.t) - 1)][2] if self.t else 0

    def skip_to(self, i: int, end: int, stops: tuple[str, ...]) -> int:
        """The index of the first stop token at bracket depth 0 (or `end`)."""
        while i < end:
            kind, text = self.t[i][0], self.t[i][1]
            if kind == "p" and text in stops:
                return i
            if kind == "p" and text in "([{":
                i = matching(self.t, i)
            i += 1
        return end

    def attrs(self, i: int, end: int) -> tuple[int, bool]:
        """Skips outer and inner attributes; whether one is `cfg(test)`."""
        test = False
        while i < end and self.text(i) == "#":
            j = i + 1 + (self.text(i + 1) == "!")
            if self.text(j) != "[":
                break
            close = matching(self.t, j)
            body = [tok[1] for tok in self.t[j + 1:close]]
            test |= body == ["cfg", "(", "test", ")"]
            i = close + 1
        return i, test

    def vis(self, i: int) -> tuple[int, str]:
        if self.text(i) != "pub":
            return i, "private"
        if self.text(i + 1) == "(" and self.text(i + 2) in ("crate", "super", "self", "in"):
            close = matching(self.t, i + 1)
            inner = " ".join(tok[1] for tok in self.t[i + 2:close]).replace(" :: ", "::")
            return close + 1, "private" if inner == "self" else f"pub({inner})"
        return i + 1, "pub"

    def items(self, i, end, module, owner, trait):
        while i < end:
            start = i
            i, test = self.attrs(i, end)
            if i >= end:  # attributes with no item after them: an inner `#![..]` file
                if test:
                    self.out.skipped.append((start, end - 1))
                break
            i, vis = self.vis(i)
            while self.text(i) in ("default", "async", "unsafe", "extern", "const") and (
                    self.text(i) != "const" or self.text(i + 1) in ("fn", "unsafe", "async", "extern")):
                i += 1 + (self.text(i) == "extern" and self.kind(i + 1) == "str")
            kw = self.text(i)
            if kw in ("type", "static", "const"):
                stop = self.skip_to(i, end, (";",))
                if self.kind(i + 1) == "id" and not test:
                    self.out.types.append(TypeDef(kw, self.text(i + 1 + (self.text(i + 1) == "mut")),
                                                  vis, module, self.line(i), self.line(stop)))
                i = stop + 1
            elif kw == "fn":
                i = self.fn(i, end, vis, module, owner, trait, test)
            elif kw == "mod":
                name, j = self.text(i + 1), i + 2
                if self.text(j) == "{":
                    close = matching(self.t, j)
                    if not test:
                        self.items(j + 1, close, module + (name,), None, None)
                    j = close
                i = j + 1
            elif kw == "impl":
                i = self.impl(i, end, module, test)
            elif kw == "trait" or kw in ("auto", "unsafe") and self.text(i + 1) == "trait":
                name = self.text(i + 1 + (kw != "trait"))
                j = self.skip_to(i, end, ("{", ";"))
                if not test:
                    self.out.types.append(TypeDef("trait", name, vis, module, self.line(i), self.line(j)))
                if self.text(j) == "{":
                    close, first = matching(self.t, j), len(self.out.fns)
                    if not test:
                        self.items(j + 1, close, module, name, name)
                    for f in self.out.fns[first:]:
                        f.vis = vis
                    j = close
                i = j + 1
            elif kw in ("struct", "enum", "union"):
                i = self.adt(i, end, kw, vis, module, test)
            elif kw == "use":
                stop = self.skip_to(i, end, (";",))
                if not test:
                    for path in flatten_use([tok[1] for tok in self.t[i + 1:stop]]):
                        self.out.uses.append(Use(path, vis, module, self.line(i)))
                i = stop + 1
            elif self.kind(i) == "id" and self.text(i + 1) == "!":
                j = i + 2 + (self.kind(i + 2) == "id")
                if self.text(j) in ("(", "[", "{"):
                    j = matching(self.t, j)
                i = j + 1 + (self.text(j + 1) == ";")
            else:
                i += 1
            if test:
                self.out.skipped.append((start, i - 1))

    def fn(self, i, end, vis, module, owner, trait, test) -> int:
        name, j = self.text(i + 1), i + 2
        if self.text(j) == "<":
            j = angle_end(self.t, j) + 1
        if self.text(j) != "(":
            return j
        close = matching(self.t, j)
        params = split_args(self.t, j, close)
        is_method = bool(params) and "self" in params[0]
        stop = self.skip_to(close + 1, end, ("{", ";"))
        if self.text(stop) == ";":
            body_end = stop
            span = (stop, stop)
        else:
            body_end = matching(self.t, stop)
            span = (stop + 1, body_end)
        if not test:
            f = Fn(name, vis, module, owner, trait,
                   self.line(i), self.line(body_end), is_method, len(params), span)
            f.sig = frozenset(tok[1] for tok in self.t[j:stop] if tok[0] == "id")
            self.body(f)
            self.out.fns.append(f)
        return body_end + 1

    def impl(self, i, end, module, test) -> int:
        j = i + 1
        if self.text(j) == "<":
            j = angle_end(self.t, j) + 1
        brace = self.skip_to(j, end, ("{", ";"))
        header = self.t[j:brace]
        names: list[list[str]] = [[]]
        depth = 0
        for kind, text, _ in header:
            if text == "<":
                depth += 1
            elif text == ">":
                depth -= 1
            elif depth == 0 and text == "for":
                names.append([])
            elif depth == 0 and text == "where":
                break
            elif depth == 0 and kind == "id" and text not in ("dyn", "mut", "unsafe"):
                names[-1].append(text)
        trait = names[0][-1] if len(names) > 1 and names[0] else None
        owner = (names[-1] or ["?"])[-1]
        if not test:
            self.out.impls.append(Impl(owner, trait, module, self.line(i)))
        if self.text(brace) != "{":
            return brace + 1
        close = matching(self.t, brace)
        if not test:
            self.items(brace + 1, close, module, owner, trait)
        return close + 1

    def adt(self, i, end, kw, vis, module, test) -> int:
        name, j = self.text(i + 1), i + 2
        if self.text(j) == "<":
            j = angle_end(self.t, j) + 1
        stop = self.skip_to(j, end, ("{", "(", ";"))
        td = TypeDef(kw, name, vis, module, self.line(i), self.line(stop))
        if self.text(stop) in ("{", "("):
            close = matching(self.t, stop)
            td.end_line = self.line(close)
            td.fields = self.fields(stop, close, kw == "enum")
            if self.text(stop) == "(":
                close = self.skip_to(close + 1, end, (";",))
            stop = close
        if not test:
            self.out.types.append(td)
        return stop + 1

    def fields(self, open_i, close_i, variants) -> list[tuple[str, str, str]]:
        out, i, index = [], open_i + 1, 0
        while i < close_i:
            i, _ = self.attrs(i, close_i)
            i, vis = self.vis(i)
            stop = self.skip_to(i, close_i, (",",))
            toks = [tok[1] for tok in self.t[i:stop]]
            if variants and toks:
                out.append((toks[0], vis, " ".join(toks[1:])))
            elif self.text(open_i) == "(" and toks:
                out.append((str(index), vis, " ".join(toks)))
            elif len(toks) > 2 and toks[1] == ":":
                out.append((toks[0], vis, " ".join(toks[2:])))
            index += 1
            i = stop + 1
        return out

    def body(self, f: Fn) -> None:
        t, (a, b) = self.t, f.span
        idents = set()
        for i in range(a, b):
            kind, text, line = t[i]
            if kind != "id":
                continue
            idents.add(text)
            nxt = i + 1
            if self.text(nxt) == "!" and self.text(nxt + 1) in ("(", "[", "{"):
                f.calls.append(Call("macro", text, (text,), None, [], line, i))
                continue
            if self.text(nxt) == "::" and self.text(nxt + 1) == "<":
                nxt = angle_end(t, nxt + 1) + 1
            if self.text(nxt) != "(" or text in KEYWORDS and text not in ("self", "Self", "crate", "super"):
                continue
            close = matching(t, nxt)
            args = split_args(t, nxt, close)
            prev = self.text(i - 1) if i > a else ""
            if prev == ".":
                recv = t[i - 2][1] if i - 2 >= a and t[i - 2][0] == "id" else None
                f.calls.append(Call("method", text, (text,), recv, args, line, i))
            elif prev != "fn":
                path, k = [text], i - 1
                while k > a and t[k][1] == "::" and t[k - 1][0] == "id":
                    path.insert(0, t[k - 1][1])
                    k -= 2
                f.calls.append(Call("fn", text, tuple(path), None, args, line, i))
        f.idents = frozenset(idents)
        body = tuple(tok[1] for tok in t[a:b])
        if body in STUB_BODIES:
            f.stub = "".join(body)


def flatten_use(toks: list[str]) -> list[tuple[str, ...]]:
    """`a::{b, c::{d as e}}` -> [(a, b), (a, c, d)]; renames keep the
    original name, `self` names its parent and a glob ends in `*`."""
    out: list[tuple[str, ...]] = []

    def walk(i: int, prefix: tuple[str, ...]) -> int:
        cur: list[str] | None = list(prefix)
        while i < len(toks):
            tok = toks[i]
            if tok == "{":
                i, cur = walk(i + 1, tuple(cur or prefix)), None
                continue
            if tok in (",", "}"):
                if cur is not None and tuple(cur) != prefix:
                    out.append(tuple(cur))
                cur, i = list(prefix), i + 1
                if tok == "}":
                    return i
                continue
            if tok == "self" and cur is not None and prefix and tuple(cur) == prefix:
                out.append(prefix)
                cur = None
            elif tok == "as":
                i += 1
            elif tok != "::" and cur is not None:
                cur.append(tok)
            i += 1
        if cur is not None and tuple(cur) != prefix:
            out.append(tuple(cur))
        return i

    walk(0, ())
    return out
