"""Check every Rust citation the Lean and Quint proofs make against the tree.

`tools/proof_scope.py` runs `ledger_drift` before any selection, so the
`Proof scope` CI job fails on every pull request that deletes, moves or
renames Rust a proof says it models. A proof must satisfy six rules:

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
5. Every cited file under a package's `tests/` is a witness. A test target of
   the package's `Cargo.toml` must mount it through `mod` declarations, and the
   same proof must name at least one `#[test]` function that file itself
   declares, as in `P::a`. An item bound after the path is always a test, never
   a helper. What a macro is passed declares nothing, except in `proptest!`,
   which expands to the tests it holds. Witnesses must have a body, run
   without ignore and be mounted without optional gates (test and unix
   are supported). This source check does not judge assertions.
6. Lean theorems and vectors and declaring Quint models require witnesses.
   Every ITF fixture must be named by a Quint model. Shared filenames
   require repository-relative paths in the model and reader.
   Each named ITF trace or Lean *Vector(s) constant needs a reader in the
   cited files. A reader may use the theorem proving the vector's value.
"""
from __future__ import annotations

import functools
import pathlib
import posixpath
import re
import tomllib
from collections import Counter
from collections.abc import Callable

from v2_guard_syntax import line_of, matching, sanitize

TITLE = "Assumptions & Code-Path Map"
RUST_ROOTS = ("crates", "courts", "packages")
PATH = re.compile(r"(?<![\w./{}*-])(?P<path>[\w./{},*-]*[\w}*]\.rs)(?![\w/])(?::(?P<first>\d+)(?:-(?P<last>\d+))?)?`?")
TEST_FILE = re.compile(rf"(?:{'|'.join(RUST_ROOTS)})/[^/]+/tests/.+")
TEST_TARGET = re.compile(r"tests/(?P<name>[^/]+?)(?:/main)?\.rs")
DIRECTORY = re.compile(r"(?<![\w./-])(?P<path>(?:crates|courts|packages)/[\w./-]+)")
NAME = r"[A-Za-z_]\w*"
# `::` may wrap onto the next line; a `.` must touch both names, or it ends a sentence or names a file.
ITEM = rf"{NAME}(?:(?:::\s*|\.(?!(?:py|md|qnt|lean|json|toml|rs)\b)){NAME})*\b(?!\.(?:py|md|qnt|lean|json|toml|rs)\b)"
SCOPED = re.compile(rf"(?<![\w:]){NAME}(?:::\s*{NAME})+\b")
TICKED = re.compile(rf"`({ITEM})(?:\([^`]*\))?`")
ATTRIBUTE = r"#\s*\[(?:[^\[\]]|\[[^\[\]]*\])*\]\s*"
TEST_FN = re.compile(rf"(?P<attributes>(?:{ATTRIBUTE})+)(?:pub(?:\s*\([^)]*\))?\s+)?fn\s+({NAME})\b[^;{{]*\{{")
TEST = re.compile(r"#\s*\[\s*test\s*\]")
INACTIVE = re.compile(r"#\s*!?\s*\[\s*(?:ignore\b|cfg\s*\((?!\s*(?:test|unix)\s*\))|cfg_attr\s*\([^]]*\b(?:cfg|ignore)\b)")
VECTOR = re.compile(r"(?m)^\s*def\s+(\w*[Vv]ectors?)\s*(?=:)")
TRACE = re.compile(r"(?:proofs/quint/(?:[\w-]+/)*)?[\w-]+\.itf\.json\b")
MODULE = re.compile(rf"(?P<attributes>(?:{ATTRIBUTE})*)(?:pub(?:\s*\([^)]*\))?\s+)?\bmod\s+(?:r#)?(?P<name>{NAME})\s*(?P<opens>[;{{])")
MODULE_PATH = re.compile(r"#\s*\[\s*path\s*=\s*")
PATH_LITERAL = re.compile(r'''r(?P<hashes>#*)"(?P<raw>.*?)"(?P=hashes)|"(?P<plain>[^"\\]*)"''', re.S)
UNRESOLVED = "\0"  # stands for a `#[path]` value this guard cannot read; no file has this name
MACRO = re.compile(r"\b(?:macro_rules\s*!\s*(?:r#)?\w+|(?!proptest\b)\w+\s*!)\s*(?P<opens>[(\[{])")
CLOSES = {"(": ")", "[": "]", "{": "}"}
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


@functools.cache
def declaring(text: str) -> str:
    """Sanitized source with the tokens passed to each macro blanked, offsets kept."""
    code, kept, done = sanitize(text), [], 0
    while macro := MACRO.search(code, done):
        opens = macro.group("opens")
        end = matching(code, macro.end() - 1, opens, CLOSES[opens])
        kept += [code[done:macro.end()], re.sub(r"[^\n]", " ", code[macro.end():end])]
        done = end
    return "".join([*kept, code[done:]])


@functools.cache
def active_code(text: str) -> str:
    """Hide disabled modules from both mount discovery and inline test discovery."""
    code = declaring(text)
    if not INACTIVE.search(code):
        return code
    if re.search(r"#\s*!\s*\[\s*cfg\s*\((?!\s*(?:test|unix)\s*\))", code):
        return ""
    kept, done = [], 0
    for module in MODULE.finditer(code):
        if module.start() < done or not INACTIVE.search(module["attributes"]):
            continue
        end = matching(code, module.end() - 1) + 1 if module["opens"] == "{" else module.end()
        kept.extend((code[done:module.start()], " " * (end - module.start())))
        done = end
    return "".join([*kept, code[done:]])


def active_tests(text: str) -> set[str]:
    code = active_code(text)
    return {fn[2] for fn in TEST_FN.finditer(code)
            if TEST.search(fn["attributes"]) and not INACTIVE.search(fn["attributes"])
            and code[fn.end():matching(code, fn.end() - 1)].strip()}


@functools.cache
def reader_names(text: str) -> set[str]:
    """String arguments such as "forkVector", "def vectors : ..." or an include_str! path."""
    names = set()
    for literal in re.finditer(r'"\s*"', sanitize(text)):
        value = text[literal.start() + 1:literal.end() - 1]
        if definition := re.match(rf"def ({NAME})\b", value):
            names.add(definition[1])
        elif re.fullmatch(NAME, value) or TRACE.fullmatch(posixpath.basename(value)):
            names.add(posixpath.basename(value))
            if path := TRACE.search(value):
                names.add(path[0])
    return names


def moved_to(text: str, code: str, module: re.Match[str]) -> str | None:
    """The value of a module's `#[path]`: found in `code`, which shares its offsets with `text`, and read there."""
    attribute = MODULE_PATH.search(code, *module.span("attributes"))
    if attribute is None:
        return None
    literal = PATH_LITERAL.match(text, attribute.end())
    return (literal.group("raw") or literal.group("plain") or UNRESOLVED) if literal else UNRESOLVED


def test_targets(package: str, manifest: str, files: dict[str, str]) -> set[str]:
    """The root files of the test targets whose `#[test]` functions `cargo test` runs for a package."""
    cargo = tomllib.loads(manifest)
    beside = {found.group("name"): path for path in files if path.startswith(f"{package}/")
              and (found := TEST_TARGET.fullmatch(path, len(package) + 1))}
    declared = {target["name"]: posixpath.normpath(posixpath.join(package, target["path"])) if "path" in target
                else beside.get(target["name"], UNRESOLVED) for target in cargo.get("test", [])}
    idle = {target["name"] for target in cargo.get("test", [])
            if not (target.get("harness", True) and target.get("test", True))}
    # As in Cargo, a declared target replaces the discovered one of the same name or path.
    discovered = {path for name, path in beside.items() if name not in declared} - set(declared.values())
    return ({path for name, path in declared.items() if name not in idle}
            | (discovered if cargo["package"].get("autotests", True) else set()))


@functools.cache
def module_files(path: str, text: str, own_directory: bool) -> list[tuple[str, bool]]:
    """Where rustc looks for each `mod name;` of a file, and whether that file's own modules sit beside it."""
    here = posixpath.dirname(path)
    base = here if own_directory else path.removesuffix(".rs")
    found: list[tuple[str, bool]] = []
    code = active_code(text)
    inline: list[tuple[int, str]] = []  # the inline modules around the scan: end and directory
    for module in MODULE.finditer(code):
        while inline and inline[-1][0] < module.start():
            inline.pop()
        directory = inline[-1][1] if inline else base
        moved = moved_to(text, code, module)
        if module.group("opens") == "{":
            inner = posixpath.join(directory, moved or module.group("name"))
            inline.append((matching(code, module.end() - 1), inner))
        elif moved:
            found.append((posixpath.normpath(posixpath.join(directory if inline else here, moved)), True))
        else:
            child = posixpath.join(directory, module.group("name"))
            found += [(f"{child}.rs", False), (f"{child}/mod.rs", True)]
    return found


class RustFile:
    """The items one Rust file declares, read from its code alone."""

    def __init__(self, text: str):
        code = sanitize(text)
        self.lines = text.count("\n") + 1
        self.words = set(re.findall(NAME, code))
        self.items = set(re.findall(rf"\b(?:fn|struct|enum|union|trait|type|const(?!\s+fn\b)|static|mod|macro_rules!)\s+(?:r#)?({NAME})", code))
        self.tests = active_tests(text) if "test" in text else set()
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


@functools.cache
def rust_file(text: str) -> RustFile:
    """Parsed once per content, so trees that differ in one file share the rest."""
    return RustFile(text)


class Tree:
    """The Rust sources a proof may cite and the `Cargo.toml` of each package, by repository-relative path
    (case-sensitive everywhere)."""

    def __init__(self, files: dict[str, str], manifests: dict[str, str]):
        self.files = files
        self.manifests = manifests

    @classmethod
    def read(cls, root: pathlib.Path) -> "Tree":
        return cls({path.relative_to(root).as_posix(): path.read_text(encoding="utf-8")
                    for top in RUST_ROOTS for path in (root / top).rglob("*.rs")
                    if "target" not in path.relative_to(root).parts},
                   {path.relative_to(root).as_posix(): path.read_text(encoding="utf-8")
                    for top in RUST_ROOTS for path in (root / top).glob("*/Cargo.toml")})

    def parsed(self, path: str) -> RustFile:
        return rust_file(self.files[path])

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

    @functools.cached_property
    def mounted(self) -> set[str]:
        """Every file a test target compiles: the roots Cargo runs and the modules they reach."""
        reached: set[str] = set()
        pending = [(path, True) for name, manifest in self.manifests.items()
                   for path in test_targets(posixpath.dirname(name), manifest, self.files)]
        while pending:
            path, own_directory = pending.pop()
            if path in self.files and path not in reached:
                reached.add(path)
                pending += module_files(path, self.files[path], own_directory)
        return reached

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
    witnesses: dict[str, tuple[int, set[str]]] = {}  # each cited test file: its first citation, the items bound to it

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
        if TEST_FILE.fullmatch(path):
            if path not in tree.mounted:
                report(cited.start(), f"cites `{path}`, which no test target mounts")
                continue
            witnesses.setdefault(path, (cited.start(), set()))[1].update(declared | named)
            for item in sorted(declared - tree.parsed(path).tests):
                report(cited.start(), f"cites `{item}`, which is not a `#[test]` function of `{path}`")
            declared = set()
        for item in sorted({re.sub(r"\s", "", item) for item in declared | named}):
            strict = any(item == re.sub(r"\s", "", other) for other in declared)
            if tree.holds(path, lambda file: file.declares(item) if strict else file.mentions(item)):
                continue
            homes = tree.homes(item)
            report(cited.start(), f"cites `{item}`, which `{path}` does not {'declare' if strict else 'mention'}; "
                   + (f"it is declared in {', '.join(homes[:3])}" if homes else "no Rust file declares it"))
    for path, (offset, bound) in witnesses.items():
        if not bound & tree.parsed(path).tests:
            report(offset, f"cites `{path}` without naming a `#[test]` it declares; write `{path}::<test>`")
    vectors = set(VECTOR.findall(text)) if name.endswith(".lean") else set()
    traces = set(TRACE.findall(text)) if name.endswith(".qnt") else set()
    if vectors or traces:
        readers = set().union(*(reader_names(tree.files[path]) for path in witnesses))
        for artifact in sorted((vectors | traces) - readers):
            # Some suites parse the proved RHS, e.g. theorem deny_vector : denyVector = ...
            theorem = re.search(rf"\btheorem\s+({NAME})\s*:\s*{re.escape(artifact)}\s*=", text)
            if not theorem or theorem[1] not in readers:
                report(text.index(artifact), f"has no cited Rust reader for `{artifact}`")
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
    if first is None and name.endswith(".qnt") and not TRACE.search(text):
        return []
    opening = text[:first.start()] if first else text
    if TITLE not in opening:
        return [f"`{name}` has no `{TITLE}` ledger before its first declaration"]
    if not PATH.search(opening, opening.index(TITLE)):
        return [f"`{name}` has an `{TITLE}` ledger that cites no Rust file"]
    if name.endswith(".qnt") or VECTOR.search(text) or re.search(r"\b(?:theorem|lemma)\s+\w", text):
        ledger = flowing(opening.partition("Rust witnesses:")[2])
        if not any(TEST_FILE.fullmatch(m["path"]) and items_after(ledger, m.end()) for m in PATH.finditer(ledger)):
            return [f"`{name}` requires a Rust witness in its ledger"]
    return []


def ledger_drift(proofs: dict[str, str], tree: Tree, traces: list[str]) -> list[str]:
    """Every missing ledger and broken Rust citation in `proofs` (path -> text)."""
    modelled = {word for text in proofs.values() for word in re.findall(NAME, re.sub(r"`[^`\n]*`", " ", text))}
    named = {trace for name, text in proofs.items() if name.endswith(".qnt") for trace in TRACE.findall(text)}
    counts = Counter(map(posixpath.basename, traces))
    missing = []
    for path in traces:
        filename = posixpath.basename(path)
        if path not in named and (counts[filename] > 1 or filename not in named):
            missing.append(f"`{path}` has no Quint model naming it")
    return missing + [problem for name, text in sorted(proofs.items())
                      for problem in header_errors(name, text) + citation_errors(name, text, tree, modelled)]
