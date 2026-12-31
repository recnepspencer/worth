"""Module DAG and relational export checks."""
from __future__ import annotations

import functools
import pathlib
import re

from v2_guard_syntax import line_of, matching, sanitize
from v2_guard_rules import ROOT
from v2_guard_tree import relative

EXPORT_CONSUMERS = {
    "worth-relational": (
        "worth-home", "worth-query-settle", "worth-query-runtime",
        "worth-query-host", "worth-query-open", "worth-query-ops",
    ),
    "worth-home": (
        "worth-query-runtime", "worth-query-host", "worth-query-open", "worth-query-ops",
    ),
}
_H2B = "H2-B: arenas, pages and inbound live changes are not yet driven by the host"

_SIGNATURE = "named by a public signature the host calls; the host uses the value without naming the type"
_STORED_FIELD = "what a public `StoredCell` signature answers with; the host's compile-fail fences name them to prove no embedder constructs one"
DEAD_EXPORT_ALLOW = {
    "worth-home": {
        "CommitNote": _SIGNATURE,
        "MergePreview": _SIGNATURE,
    },
    "worth-relational": {
        **dict.fromkeys((
            "ExtractInput",
            "PageCodec", "PagedTreeStore"), _H2B),
        **dict.fromkeys((
            "CommitLifecycle", "HomeOperation", "ProtectionCheck"),
            "operations exercised directly by the CAD graph court"),
        **dict.fromkeys(("BrokenReference", "CommitStageSpec", "HomeStageSpec", "SourceRead"), _SIGNATURE),
        **dict.fromkeys((
            "GroupName",
            "GroupPart", "Lineage", "LineageOp", "Movement",
            "OfGroup", "OfRelation",
            "RelationName"), _SIGNATURE),
        "MAX_COMMIT_SUMMARY": "the bound Tx::note refuses past; an embedder sizes summaries by it",
        "LandedRow": "exercised by worth-home Tier-1 witnessed_rows wake tests",
        **dict.fromkeys(("SpillKind", "SpillRef", "StoredValue"), _STORED_FIELD),
        "SPILL_THRESHOLD_BYTES": "the size at which a field is stored outside its row; an embedder sizes fields by it",
    },
}

MODULE_PATH = re.compile(r"(?<![\w:$])(?:\$crate|crate)\s*::\s*|(?<![\w:])(?:self\s*::\s*)?(?:super\s*::\s*)+")
INLINE_MOD = re.compile(r"(?<![\w])mod\s+(\w+)\s*\{")
WORD = re.compile(r"\w+")
def module_path(src: pathlib.Path, path: pathlib.Path) -> list[str]:
    """The module path a source file declares, relative to the crate root."""
    parts = relative(path, src).removesuffix(".rs").split("/")
    if parts in (["lib"], ["main"]):
        return []
    return parts[:-1] if parts[-1] == "mod" else parts


def path_heads(code: str, k: int) -> list[tuple[str, int]]:
    """The first segment after a path prefix ending at `k`, or each first
    segment of a `{..}` group there, with its offset."""
    if k < len(code) and code[k] == "{":
        close, heads, depth, fresh = matching(code, k), [], 0, True
        j = k + 1
        while j < close:
            c = code[j]
            if c in "{(":
                depth += 1
            elif c in "})":
                depth -= 1
            elif c == "," and depth == 0:
                fresh = True
            elif fresh and not c.isspace():
                fresh = False
                word = WORD.match(code, j)
                if word and depth == 0:
                    heads.append((word.group(), j))
                    j = word.end()
                    continue
            j += 1
        return heads
    word = WORD.match(code, k)
    return [(word.group(), k)] if word else []


USE_TOKEN = re.compile(r"\w+|::|[{},*]")
TOP_ITEM = re.compile(
    r"\bpub\b(?:\s*\([^)]*\))?\s+(?:(?:const|async|unsafe|extern)\s+)*"
    r"(?:struct|enum|union|trait|fn|type|const|static|mod)\s+(\w+)")
# The single exception to re-export resolution: the crate's `Error`, in the
# packages listed. Every module returns the crate error, and the error enum
# names its payload types (an id, a census, a refusal detail) owned by the
# modules that refuse with them, so `crate::Error` from such a module back to
# `error` would close a cycle that is no layering fault: the enum is the
# crate's one failure vocabulary, not a layer. It is documented and single,
# not a pattern: it covers the name `Error` alone, and only when the root
# re-exports it from `error` (not `crate::error::..`, any other name `error`
# exports, or an `Error` re-exported from another module), only here, and only where the payloads
# cannot honestly move into `error`. A package whose `error` module imports no
# sibling top-level module is a leaf and needs no entry; a listed one that is
# a leaf is reported as a stale entry.
ERROR_EDGE_EXEMPT = frozenset({"worth-authz", "worth-id", "worth-relational", "worth-signal"})


def use_trees(code: str) -> list[str]:
    """The tree of each `use` item at the top level of a module's code."""
    trees, depth = [], 0
    k = 0
    for m in re.finditer(r"[{}]|\buse\s+", code):
        if m.start() < k:
            continue
        if m.group() == "{":
            depth += 1
        elif m.group() == "}":
            depth -= 1
        elif depth == 0:
            end = code.find(";", m.end())
            end = len(code) if end < 0 else end
            trees.append(code[m.end():end])
            k = end
    return trees


def flatten_use(tree: str) -> list[tuple[list[str], str]]:
    """Each (path, bound name) a use tree imports; a glob binds `*`."""
    tokens = USE_TOKEN.findall(tree)
    out: list[tuple[list[str], str]] = []

    def parse(i: int, prefix: list[str]) -> int:
        segments = list(prefix)
        while i < len(tokens):
            tok = tokens[i]
            if tok == "{":
                i += 1
                while i < len(tokens) and tokens[i] != "}":
                    if tokens[i] == ",":
                        i += 1
                        continue
                    i = parse(i, segments)
                return i + 1
            if tok == "*":
                out.append((segments, "*"))
                return i + 1
            if tok in ("}", ","):
                return i
            if tok == "::":
                i += 1
                continue
            if tok == "self" and segments:  # `m::{self, ..}` binds `m` itself
                out.append((segments, segments[-1]))
                return i + 1
            segments.append(tok)
            i += 1
            if i < len(tokens) and tokens[i] == "as" and i + 1 < len(tokens):
                out.append((segments, tokens[i + 1]))
                return i + 2
            if i >= len(tokens) or tokens[i] != "::":
                out.append((segments, tok))
                return i
        return i

    parse(0, [])
    return out


def module_file(src: pathlib.Path, segments: list[str]) -> pathlib.Path | None:
    for candidate in (src.joinpath(*segments).with_suffix(".rs"), src.joinpath(*segments, "mod.rs")):
        if candidate.is_file():
            return candidate
    return None


def public_names(code: str) -> set[str]:
    """Names a module file exposes to a glob import: its top-level `pub`
    items and the names its top-level `pub use` items bind."""
    names = set()
    top = lambda k: code.count("{", 0, k) == code.count("}", 0, k)
    for m in TOP_ITEM.finditer(code):
        if top(m.start()):
            names.add(m.group(1))
    for m in re.finditer(r"\bpub\b(?:\s*\([^)]*\))?\s+use\s+([^;]*);", code):
        if top(m.start()):
            names |= {name for _, name in flatten_use(m.group(1)) if name != "*"}
    return names


def lib_reexports(guard: Guard, src: pathlib.Path, tops: set[str], package: str) -> dict[str, str]:
    """Each name the crate root binds with a `use` (any visibility: a child
    module reaches a private root import too) to the top-level module that
    owns it, so `crate::Name` is an edge to that module. A glob binds every
    name the module path exposes."""
    root = next((src / f for f in ("lib.rs", "main.rs") if (src / f).is_file()), None)
    if root is None:
        return {}
    owners: dict[str, str] = {}
    for tree in use_trees(sanitize(guard.tree.read(root))):
        for segments, name in flatten_use(tree):
            while segments and segments[0] in ("crate", "self"):
                segments = segments[1:]
            if not segments or segments[0] not in tops:
                continue
            if name == "*":
                target = module_file(src, segments)
                files = [target] if target else guard.tree.rust(src.joinpath(segments[0]))
                for path in files:
                    for exposed in public_names(sanitize(guard.tree.read(path))):
                        owners.setdefault(exposed, segments[0])
            elif name != "_" and name != segments[0]:
                owners[name] = segments[0]
    # The exemption covers the crate's own `error` enum alone: an `Error` the
    # root re-exports from any other module is an ordinary edge.
    if package in ERROR_EDGE_EXEMPT and owners.get("Error") == "error":
        del owners["Error"]
    return owners


def mounted_modules(guard: Guard, src: pathlib.Path, files):
    """Resolve in-crate directory modules that Rust mounts under a different parent."""
    mounts = {}
    for path in files:
        if path.name not in ("lib.rs", "mod.rs"):
            continue
        code = guard.tree.read(path)
        for match in re.finditer(r'(?m)^#\[path = "([^"]+/mod.rs)"\]\s*mod (\w+);', code):
            # Ignore examples in comments and string literals.
            if sanitize(code)[match.start()] != "#":
                continue
            target = (path.parent / match[1]).resolve()
            if target in files and target.is_relative_to(src):
                mounts[target.parent] = [*module_path(src, path), match[2]]
    return mounts


def module_edges(own: list[str], tops: set[str], code: str,
                 reexports: dict[str, str] | None = None):
    """Each (target top-level module, offset) a file under one top-level module
    names, directly or through a name the crate root re-exports."""
    reexports = reexports or {}
    for module, head, offset in module_paths(tuple(own), code):
        if module:
            yield module, offset
        elif head in tops:
            yield head, offset
        elif head in reexports:
            yield reexports[head], offset


@functools.cache
def module_paths(file_path: tuple[str, ...], code: str) -> tuple[tuple[str, str, int], ...]:
    """Each crate-relative path a file at `file_path` writes, with its offset:
    (the top-level module it stays in, "", the offset of its prefix), or
    ("", each head it names under the crate root, the head's offset)."""
    found = []
    file_path = list(file_path)
    inline = [(m.group(1), m.end() - 1, matching(code, m.end() - 1)) for m in INLINE_MOD.finditer(code)]
    for m in MODULE_PATH.finditer(code):
        here = file_path + [name for name, a, b in inline if a < m.start() < b]
        prefix = m.group()
        pops = len(here) if "crate" in prefix else len(re.findall(r"\bsuper\b", prefix))
        heads = path_heads(code, m.end())
        if pops > len(here):
            continue
        rest = here[:len(here) - pops]
        if rest:
            found.append((rest[0], "", m.start()))
            continue
        found += (("", head, offset) for head, offset in heads)
    return tuple(found)


def strongly_connected(nodes: list[str], edges: dict[str, set[str]]) -> list[list[str]]:
    """Tarjan's strongly connected components."""
    index: dict[str, int] = {}
    low: dict[str, int] = {}
    stack: list[str] = []
    on_stack: set[str] = set()
    components: list[list[str]] = []

    def visit(v: str) -> None:
        index[v] = low[v] = len(index)
        stack.append(v)
        on_stack.add(v)
        for w in sorted(edges.get(v, ())):
            if w not in index:
                visit(w)
                low[v] = min(low[v], low[w])
            elif w in on_stack:
                low[v] = min(low[v], index[w])
        if low[v] == index[v]:
            component = []
            while True:
                w = stack.pop()
                on_stack.discard(w)
                component.append(w)
                if w == v:
                    break
            components.append(sorted(component))

    for v in nodes:
        if v not in index:
            visit(v)
    return components


def check_module_dag(guard: Guard, crate: pathlib.Path) -> None:
    src = crate / "src"
    files = guard.tree.rust(src)
    mounts = mounted_modules(guard, src, files)
    placed = [relative(p, src).split("/") for p in files]
    tops = {parts[0] for parts in placed if len(parts) > 1}
    tops |= {parts[0].removesuffix(".rs") for parts in placed if len(parts) == 1} - {"lib", "main"}
    reexports = lib_reexports(guard, src, tops, crate.name)
    # (from, to) -> the first place the edge appears, as `file:line` under src/.
    seen: dict[tuple[str, str], str] = {}
    for path in files:
        mount = next((base for base in path.parents if base in mounts), None)
        own = (mounts[mount] + module_path(mount, path) if mount
               else module_path(src, path))
        if not own:
            continue
        code = sanitize(guard.tree.read(path))
        for target, offset in module_edges(own, tops, code, reexports):
            if target != own[0] and (own[0], target) not in seen:
                seen.setdefault((own[0], target), f"{relative(path, src)}:{line_of(code, offset)}")
    if crate.name in ERROR_EDGE_EXEMPT and not any(a == "error" for a, _ in seen):
        guard.error(guard.rel(src), "`error` is a leaf module; drop the package from ERROR_EDGE_EXEMPT")
    edges: dict[str, set[str]] = {}
    for a, b in seen:
        edges.setdefault(a, set()).add(b)
    for component in strongly_connected(sorted(tops), edges):
        if len(component) < 2:
            continue
        inner = sorted((a, b) for a, b in seen if a in component and b in component)
        if len(inner) == len(component):  # one simple cycle: walk it from its first module
            order = [component[0]]
            while len(order) <= len(component):
                order.append(next(b for a, b in inner if a == order[-1]))
            places = ", ".join(seen[(a, b)] for a, b in zip(order, order[1:]))
            guard.error(guard.rel(src), f"module cycle {' -> '.join(order)} ({places})")
        else:
            places = ", ".join(f"{a} -> {b} ({seen[(a, b)]})" for a, b in inner)
            guard.error(guard.rel(src), f"module cycle among {', '.join(component)}: {places}")


def check_dead_exports(guard: Guard) -> None:
    for exporter, consumers in EXPORT_CONSUMERS.items():
        check_exports(guard, exporter, consumers)


def check_exports(guard: Guard, exporter: str, consumers: tuple[str, ...]) -> None:
    allowed = DEAD_EXPORT_ALLOW[exporter]
    module = exporter.replace("-", "_")
    consumer_list = " or ".join(consumers)
    lib = ROOT / "crates" / exporter / "src/lib.rs"
    if not lib.is_file():
        return
    code = sanitize(guard.tree.read(lib))
    exported: dict[str, int] = {}
    for m in re.finditer(r"\bpub\b(?:\s*\([^)]*\))?\s+use\s+([^;]*);", code):
        for _, name in flatten_use(m.group(1)):
            if name not in ("*", "_"):
                exported.setdefault(name, line_of(code, m.start()))
    named = set()
    for path in (p for c in consumers for p in guard.tree.rust(ROOT / "crates" / c / "src")):
        named |= names_in(module, sanitize(guard.tree.read(path)))
    rel = guard.rel(lib)
    for name, line in sorted(exported.items()):
        if name not in named and name not in allowed:
            guard.error(f"{rel}:{line}", f"`{name}` is re-exported but {consumer_list} never names it; "
                        "drop the export or list it in DEAD_EXPORT_ALLOW with its reason")
    for name in sorted(allowed):
        if name not in exported:
            guard.error(rel, f"DEAD_EXPORT_ALLOW lists `{name}`, which is not re-exported; drop it from the list")
        elif name in named:
            guard.error(rel, f"DEAD_EXPORT_ALLOW lists `{name}`, which {consumer_list} now names; drop it from the list")


@functools.cache
def names_in(module: str, code: str) -> frozenset[str]:
    """The names a consumer's code writes. A name after `::` is a variant or
    item of something else, unless the path is the exporter's own."""
    return frozenset(re.findall(r"(?<!::)\b(\w+)\b", code)) | frozenset(re.findall(rf"\b{module}::(\w+)\b", code))
