"""Check every Rust citation the Lean and Quint proofs make against the tree.

`tools/proof_scope.py` runs `ledger_drift` before any selection, so the
`Proof scope` CI job fails on every pull request that deletes, moves or
renames Rust a proof says it models. A proof must satisfy four rules:

1. It opens with an `Assumptions & Code-Path Map` ledger, before its first
   declaration, and the ledger cites at least one Rust file. Only a `.qnt`
   file that declares nothing, a bare instance of another module's constants,
   is exempt: the model it imports carries the ledger.
2. Every `.rs` path anywhere in the file is repository-relative and names a
   file in the tree: no shorthand (`commit/fence.rs`), brace list or glob,
   since none of those can be checked without guessing. A `:42` or `:10-20`
   suffix must lie inside the file, and a cited directory must exist.
3. Every Rust item cited with a path exists there. Backticks mark an item;
   bare words count when they look like code (`Home::undo`, `admit_tx`). Two
   families of wording bind an item to a path P:

     P (`a`, `b`)    P: a, b    P::a    P `a`        P declares the item;
     `a` and `b` in P    `a` (P)    (`a`, `b`, P)    P declares or uses it.

   A declared `Type::item` is a method, associated item, variant or field of
   `Type` in that file. A `mod.rs` also answers for its submodules. Comments
   and strings in the Rust file never count. Other wording binds nothing.
4. Every `Type::item` it names, beside a path or not, is one some Rust file
   declares, whenever the tree declares `Type` or no longer knows the word;
   and a `snake_case` name in backticks is one the Rust or a proof still uses.
"""
from __future__ import annotations

import functools
import pathlib
import re
from collections.abc import Callable

from v2_guard_syntax import line_of, matching, sanitize

TITLE = "Assumptions & Code-Path Map"
RUST_ROOTS = ("crates", "courts", "packages")
PATH = re.compile(r"(?<![\w./{}*-])(?P<path>[\w./{},*-]*[\w}*]\.rs)(?![\w/])(?::(?P<first>\d+)(?:-(?P<last>\d+))?)?`?")
DIRECTORY = re.compile(r"(?<![\w./-])(?P<path>(?:crates|courts|packages)/[\w./-]+)")
NAME = r"[A-Za-z_]\w*"
# `::` may wrap onto the next line; a `.` must touch both names, or it ends a sentence or names a file.
ITEM = rf"{NAME}(?:(?:::\s*|\.(?!(?:py|md|qnt|lean|json|toml|rs)\b)){NAME})*\b(?!\.(?:py|md|qnt|lean|json|toml|rs)\b)"
SCOPED = re.compile(rf"(?<![\w:]){NAME}(?:::\s*{NAME})+\b")
TICKED = re.compile(rf"`({ITEM})(?:\([^`]*\))?`")
CODE_LIKE = re.compile(r"::|_|\w\.\w|[a-z][A-Z]")
DECLARES = {
    ".lean": re.compile(r"^\s*(?:@\[[^\]]*\]\s*)?(?:(?:private|protected|noncomputable|partial)\s+)*"
                        r"(?:theorem|lemma|def|abbrev|structure|inductive|class|instance|opaque|axiom)\b", re.M),
    ".qnt": re.compile(r"^\s*(?:pure\s+)?(?:val|def|var|const|type|action|temporal|run|assume)\b", re.M),
}


def flowing(text: str) -> str:
    """The proof with each line's comment marker blanked, offsets kept, so wrapped prose reads on."""
    return re.sub(r"^[ \t]*(?://+|--(?!/))", lambda m: " " * len(m.group()), text, flags=re.M)


def segments(item: str) -> list[str]:
    return re.split(r"::|\.", re.sub(r"\s", "", item))


class RustFile:
    """The items one Rust file declares, read from its code alone."""

    def __init__(self, text: str):
        code = sanitize(text)
        self.lines = text.count("\n") + 1
        self.words = set(re.findall(NAME, code))
        self.items = set(re.findall(rf"\b(?:fn|struct|enum|union|trait|type|const(?!\s+fn\b)|static|mod|macro_rules!)\s+(?:r#)?({NAME})", code))
        self.types = set(re.findall(rf"\b(?:struct|enum|union|trait)\s+({NAME})", code))
        self.members: set[tuple[str, str]] = set()
        for found in re.finditer(r"\b(impl|trait|enum|struct|union)\b([^;{}()]*(?:\([^;{}]*)?)\{", code):
            kind, header = found.group(1), found.group(2)
            body = code[found.end():matching(code, found.end() - 1)]
            owners = re.findall(NAME, header) if kind == "impl" else re.findall(NAME, header)[:1]
            names = self.associated(body) if kind in ("impl", "trait") else self.listed(body)
            self.members |= {(owner, name) for owner in owners for name in names}
            self.items |= names | set(owners)

    @staticmethod
    def associated(body: str) -> set[str]:
        return set(re.findall(rf"\b(?:fn|const(?!\s+fn\b)|type)\s+({NAME})", body))

    @staticmethod
    def listed(body: str) -> set[str]:
        """Variant or field names: what opens each top-level entry of an enum or struct body."""
        flat, depth = [], 0
        for char in re.sub(r"#\s*\[[^\]]*\]|\bpub(?:\s*\([^)]*\))?", " ", body):
            depth -= char in ")}]"
            flat.append(char if depth == 0 else " ")
            depth += char in "({["
        return set(re.findall(rf"(?:^|,)\s*({NAME})", "".join(flat)))

    def declares(self, item: str) -> bool:
        *_, owner, name = ["", *segments(item)]
        return (owner, name) in self.members if owner[:1].isupper() else name in self.items

    def mentions(self, item: str) -> bool:
        return self.declares(item) or self.words.issuperset(segments(item))


class Tree:
    """The Rust sources a proof may cite, by repository-relative path (case-sensitive everywhere)."""

    def __init__(self, files: dict[str, str]):
        self.files = files

    @classmethod
    def read(cls, root: pathlib.Path) -> "Tree":
        return cls({path.relative_to(root).as_posix(): path.read_text(encoding="utf-8")
                    for top in RUST_ROOTS for path in (root / top).rglob("*.rs")
                    if "target" not in path.relative_to(root).parts})

    @functools.cache
    def parsed(self, path: str) -> RustFile:
        return RustFile(self.files[path])

    @functools.cached_property
    def directories(self) -> set[str]:
        return {parent.as_posix() for path in self.files for parent in pathlib.PurePosixPath(path).parents}

    @functools.cached_property
    def words(self) -> set[str]:
        return set().union(*(self.parsed(path).words for path in self.files))

    @functools.cached_property
    def types(self) -> set[str]:
        return set().union(*(self.parsed(path).types for path in self.files))

    @functools.cached_property
    def members(self) -> set[tuple[str, str]]:
        return set().union(*(self.parsed(path).members for path in self.files))

    def lacks(self, owner: str, name: str) -> bool:
        """Whether `owner::name` names nothing: standard and macro-made types, which no file declares, pass."""
        return (owner, name) not in self.members and (owner in self.types or owner not in self.words)

    def holds(self, path: str, test: Callable[[RustFile], bool]) -> bool:
        """Whether the file, or a submodule of a `mod.rs`, passes `test`."""
        under = path.removesuffix("mod.rs") if path.endswith("/mod.rs") else path
        return test(self.parsed(path)) or any(test(self.parsed(other)) for other in self.files if other.startswith(under))

    def homes(self, item: str) -> list[str]:
        """Where an item is declared now, for the diagnostic."""
        name = segments(item)[-1]
        return [path for path in sorted(self.files) if name in self.files[path] and self.parsed(path).declares(item)]


def listed_items(body: str, after_colon: bool) -> set[str]:
    """The items a list names: marked or code-like entries, or every entry of a plain list of words."""
    flat = body
    while flat != (flat := re.sub(r"\([^()]*\)", " ", flat)):
        pass
    entries = [entry for part in re.split(r",|;|\band\b", flat) if (entry := part.strip(" \n."))]
    leads = [re.match(rf"(`?)({ITEM})(?:\(\))?`?(?=[\s:]|$)", entry) for entry in entries]
    named = [lead is not None and bool(lead.group(1) or CODE_LIKE.search(lead.group(2))) for lead in leads]
    plain = "`" not in flat and all(re.fullmatch(ITEM, entry) for entry in entries) and (after_colon or any(named))
    if after_colon and not plain and not named[:1] == [True]:
        return set()  # the colon opens an explanation, not a list
    return {lead.group(2) for lead, code in zip(leads, named) if lead and (code or plain)}


def items_after(text: str, end: int) -> set[str]:
    """Items bound by what follows a path ending at `end`."""
    rest = text[end:]
    if scoped := re.match(rf"::\s*({ITEM})", rest):
        return {scoped.group(1)}
    if opened := re.match(r"\s*\(", rest):
        body = rest[opened.end():matching(rest, opened.end() - 1, "(", ")")]
        body = body[:found.start()] if (found := PATH.search(body)) else body
        return set(TICKED.findall(body)) | listed_items(body, after_colon=False)
    if re.match(r":\s", rest):
        stop = re.search(r"\n[ \t]*\n|\n[ \t]*-/|\.\s|;", rest)
        body = rest[1:stop.start() if stop else len(rest)]
        body = body[:found.start()] if (found := PATH.search(body)) else body
        return listed_items(body, after_colon=True)
    if ticked := re.match(r"\s+" + TICKED.pattern, rest):
        return {ticked.group(1)}
    bare = re.match(rf"[ \t]*\n?[ \t]+({ITEM})", rest)
    return {bare.group(1)} if bare and CODE_LIKE.search(bare.group(1)) else set()


def items_before(text: str, start: int) -> set[str]:
    """Items bound by what leads up to a path starting at `start`."""
    lead = text[max(0, start - 600):start].rstrip("`")
    one = rf"(?:`{ITEM}(?:\([^`]*\))?`|{NAME}(?:::\s*{NAME})+)"
    # A comma alone may end a clause, so it joins items only before an `and` or inside a parenthesis.
    chain = (re.search(rf"((?:{one},\s+)*{one},?\s+and\s+{one})\s+in\s+$", lead)
             or re.search(rf"\(((?:{one},\s+)*{one})\s+in\s+$", lead) or re.search(rf"({one})\s+in\s+$", lead))
    listed = re.search(rf"\(\s*((?:{one},\s+)+)$", lead)
    beside = re.search(rf"({one})\s+\($", lead)
    found = chain or listed or beside
    return {re.sub(r"\([^)]*\)$", "", item.strip("`")) for item in re.findall(one, found.group(1))} if found else set()


def citation_errors(name: str, text: str, tree: Tree, modelled: set[str]) -> list[str]:
    """Every Rust path or item `text` cites that the tree does not have. `modelled`: names the proofs use in code."""
    problems, flow = [], flowing(text)

    def report(offset: int, message: str) -> None:
        problems.append(f"`{name}:{line_of(text, offset)}` {message}")

    for cited in PATH.finditer(flow):
        path = cited.group("path")
        if path.split("/")[0] not in RUST_ROOTS or re.search(r"[{},*]|\.\.", path):
            report(cited.start(), f"cites `{path}`, which is not an explicit path; write one "
                                  "`crates/<crate>/.../<file>.rs` per file")
            continue
        if path not in tree.files:
            report(cited.start(), f"cites missing Rust file `{path}`")
            continue
        last = int(cited.group("last") or cited.group("first") or 1)
        if not int(cited.group("first") or 1) <= last <= tree.parsed(path).lines:
            report(cited.start(), f"cites lines of `{path}` past its end ({tree.parsed(path).lines} lines)")
        declared, named = items_after(flow, cited.end()), items_before(flow, cited.start())
        for item in sorted({re.sub(r"\s", "", item) for item in declared | named}):
            strict = any(item == re.sub(r"\s", "", other) for other in declared)
            if tree.holds(path, lambda file: file.declares(item) if strict else file.mentions(item)):
                continue
            homes = tree.homes(item)
            report(cited.start(), f"cites `{item}`, which `{path}` does not {'declare' if strict else 'mention'}; "
                   + (f"it is declared in {', '.join(homes[:3])}" if homes else "no Rust file declares it"))
    own = set(re.findall(rf"\b(?:module|as|namespace)\s+({NAME})", text))  # the proof's own modules and their aliases
    for cited in SCOPED.finditer(flow):
        *_, owner, item = segments(cited.group())
        if owner[:1].isupper() and owner not in own and tree.lacks(owner, item):
            report(cited.start(), f"names `{owner}::{item}`, which no Rust file declares")
    for cited in TICKED.finditer(flow):
        if re.fullmatch(r"[a-z]\w*_\w*", item := cited.group(1)) and item not in tree.words and item not in modelled:
            report(cited.start(), f"names `{item}`, which no Rust file or proof uses")
    for cited in DIRECTORY.finditer(flow):
        path = cited.group("path").rstrip("./")
        if not path.endswith(".rs") and path not in tree.directories:
            report(cited.start(), f"cites missing directory `{path}`")
    return problems


def header_errors(name: str, text: str) -> list[str]:
    """Why `text` does not open with a ledger that cites Rust."""
    first = DECLARES[pathlib.PurePosixPath(name).suffix].search(text)
    if first is None and name.endswith(".qnt"):
        return []
    opening = text[:first.start()] if first else text
    if TITLE not in opening:
        return [f"`{name}` has no `{TITLE}` ledger before its first declaration"]
    if not PATH.search(opening, opening.index(TITLE)):
        return [f"`{name}` has an `{TITLE}` ledger that cites no Rust file"]
    return []


def ledger_drift(proofs: dict[str, str], tree: Tree) -> list[str]:
    """Every missing ledger and broken Rust citation in `proofs` (path -> text)."""
    modelled = {word for text in proofs.values() for word in re.findall(NAME, re.sub(r"`[^`\n]*`", " ", text))}
    return [problem for name, text in sorted(proofs.items())
            for problem in header_errors(name, text) + citation_errors(name, text, tree, modelled)]
