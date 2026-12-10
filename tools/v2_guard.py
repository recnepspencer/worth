#!/usr/bin/env python3
"""Enforce the WORTH v2 core shape: package DAG, size ceilings and banned tokens.

Usage:
  python3 tools/v2_guard.py            # check; exit 1 on any error
  python3 tools/v2_guard.py --table    # also print the prod LOC table as Markdown
  python3 tools/v2_guard.py --blast-radius  # also print rebuild blast radius and critical path

Blast LOC of a package is its prod LOC plus that of every package depending on
it, transitively, through the dependencies its Cargo.toml actually declares:
the code an edit to it can force to rebuild. The critical path is the deepest
chain of dependencies, measured in packages and in prod LOC.

Core packages live in crates/<name>. Tier-2 courts live in courts/ and are
outside the core; no core package may depend on one. Token rules run on source
with comments and string literals blanked, so prose may name what code may not
use. Markers are ordinary comments directly above the item they excuse:

  // v2-guard: plain-data   a pub struct whose pub fields are its whole contract
  // v2-guard: law-trait    a pub trait that states a type law (codec, monoid,
                            type-state), not a seam an environment implements

Manifest rules resolve each dependency to its real package name (`package =`
in the entry or in the inherited workspace entry), so an alias such as
`store = { package = "worth-store", .. }` is checked as worth-store.

Rules over every crates/*/src/** file, beside the per-package ones:
  - hash collections (HashMap, HashSet, hash_map, hash_set, hashbrown,
    RandomState) are banned in every package, not only in packages 1-13;
  - OS time and sleep (`SystemTime::now`, `Instant::now`, `thread::sleep`,
    and `.elapsed()` on a time value, by the heuristic at TIME_TOKEN) appear
    only in the OS clock adapter, inside its SystemClock impl, at the count
    pinned in OS_CLOCK_ADAPTER;
  - no global mutable state: a `static` (or `thread_local!` static) holding a
    lock, cell, once-cell or `AtomicPtr`, `static mut` and `lazy_static!` are
    banned; Atomic integer id counters and `LazyLock` of plain data are not;
  - each package's top-level modules form a DAG: `crate::m` and `super::`
    paths that reach another top-level module are edges, and so is
    `crate::Name` for a name the crate root binds with a `use` from module m
    (`pub use m::Name`, grouped, renamed or glob), save the one documented
    `Error` exception at ERROR_EDGE_EXEMPT; every cycle is reported with one
    source location per edge;
  - no `allow`/`expect`/`warn` attribute names a workspace-denied clippy lint
    (or a group holding one), except the no-op
    `cfg_attr(verus_keep_ghost, allow(clippy::as_conversions))`;
  - structs named `*StageSpec`/`*GateSpec` join the sealed structs (no `..` in
    their literals or patterns) and never implement `Default`;
  - every name the worth-relational root re-exports (`pub use`) is named
    somewhere in worth-query-host/src, its one production consumer, or is
    listed in DEAD_EXPORT_ALLOW with the reason it stays public; a listed
    name that gains a host caller or stops being exported is reported too,
    so the list cannot go stale.
The Verus shim at VERUS_SHIM, which every Verus kernel mounts by `#[path]`,
is checked as source of packages 1-13.
The root Cargo.toml must deny every lint in CLIPPY_DENY, and every core
Cargo.toml must inherit them with `[lints] workspace = true`.
"""

from __future__ import annotations

import functools
import pathlib
import re
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parents[1]

# Ordered: the position is the package number. Packages 1-13 carry the
# determinism and no-serde rules. worth-signal-wasm is deferred, not core.
CORE: dict[str, tuple[frozenset[str], int]] = {
    "worth-id": (frozenset(), 1_500),
    "worth-value": (frozenset({"worth-id"}), 12_000),
    "worth-expr": (frozenset({"worth-value"}), 16_000),
    "worth-ptree": (frozenset({"worth-id"}), 8_000),
    "worth-exec": (frozenset({"worth-id"}), 7_000),
    "worth-merge": (frozenset({"worth-id"}), 8_500),
    "worth-signal": (frozenset({"worth-id", "worth-ptree", "worth-exec"}), 20_000),
    "worth-store": (frozenset({"worth-id", "worth-exec"}), 42_000),
    "worth-authz": (frozenset({"worth-id", "worth-value", "worth-ptree"}), 10_000),
    "worth-relational": (frozenset({
        "worth-id", "worth-value", "worth-ptree", "worth-exec",
        "worth-merge", "worth-signal", "worth-store", "worth-authz"}), 58_000),
    # worth-id derives entity table ids once, at expansion time.
    "worth-macros": (frozenset({"worth-id"}), 10_000),
    "worth-query-decl": (frozenset({
        "worth-id", "worth-value", "worth-expr", "worth-authz", "worth-macros"}), 8_000),
    "worth-query-host": (frozenset({
        "worth-id", "worth-value", "worth-query-decl", "worth-relational", "worth-signal",
        "worth-store", "worth-exec", "worth-authz", "worth-merge"}), 24_000),
    "worth-http": (frozenset({"worth-query-decl", "worth-query-host"}), 8_000),
    "worth-net": (frozenset({"worth-http", "worth-query-host"}), 4_000),
    "worth-devtools": (frozenset({"worth-query-host", "worth-store"}), 7_000),
}
DETERMINISTIC = frozenset(list(CORE)[:13])
# Userland packages in packages/ sit above the facade, outside the core and
# its ceiling, and may import only the consumer facades: the firewall that
# proves an application builds on worth-query-decl + worth-query-host alone.
USERLAND_FACADE = frozenset({"worth-query-decl", "worth-query-host", "worth-macros"})
PROC_MACRO = "worth-macros"
SEAMS = frozenset({
    "Media", "NodeStore", "Index", "Producer", "FactReader", "ReadView",
    "EffectDriver", "KeyProvider", "Clock", "FreshAuthenticator"})
DYN_STD = frozenset({"Fn", "FnMut", "FnOnce", "Error", "Display", "Debug", "Write", "Read", "Iterator"})
MAX_FILE_LINES = 400
VERUS_SHIM = "tools/verus/verus_macros.rs"
MAX_PUB_GENERICS = 6
MAX_PUB_ARGS = 6
INLINE_ALWAYS_BODY = 15
INLINE_PUB_BODY = 25
DOCTEST_LINES = (10, 20)
UNSAFE_EXEMPT_FILE = ("worth-store", "src/media/os_synchronization.rs")
FORBID_FORMS = (
    "#![forbid(unsafe_code)]",
    "#![cfg_attr(not(verus_keep_ghost), forbid(unsafe_code))]",
)
BAD_TEST_NAME = re.compile(
    r"(^|_)(r\d+|round_?\d+|hardening\w*|fix_?\d+|misc|smoke|sanity|basic|works|wip|tmp|todo"
    r"|issue_?\d+|pr_?\d+|ticket_?\d+|bug_?\d+|regression_?\d+)($|_)|^test_|_\d+$")
MIRROR = "proof" + "-mirror:"
EXPORTER, EXPORT_CONSUMER = "worth-relational", "worth-query-host"
_H2B = "H2-B: effect drivers, arenas, pages, history-dependent producers and inbound live changes are not yet driven by the host"
_LIFECYCLE = "lifecycle registry: the tables the lifecycle-gates court certifies exhaustively"
_SIGNATURE = "named by a public signature the host calls; the host uses the value without naming the type"
DEAD_EXPORT_ALLOW: dict[str, str] = {
    **dict.fromkeys((
        "Arena", "DerivedReport", "DriveReport", "EffectDriver", "ExtractInput", "Incoming",
        "InvariantDecl", "LiveChange", "Outgoing", "PageCodec", "PagedTreeStore", "Producer"), _H2B),
    **dict.fromkeys((
        "BranchPrecondition", "CommitLifecycle", "CommitStage", "CommitStageSpec", "ConflictSurface",
        "EditConflict", "EntityLifecycle", "EntityStageSpec", "HomeLifecycle",
        "HomeOperation", "HomeStageSpec", "NameStanding", "ProtectionCheck",
        "Publication", "Restoration", "SourceRead", "Writability"), _LIFECYCLE),
    **dict.fromkeys((
        "AspectMerge", "BranchRef", "CommitFacts", "CommitNote", "ExpectedHeadToken", "GroupName",
        "GroupPart", "Lineage", "LineageOp", "MergeLanding", "MergePreview", "Movement",
        "NameHolder", "NameKind", "OfGroup", "OfRelation", "PersistentName", "RelationEdge",
        "RelationName", "no_note"), _SIGNATURE),
    "MAX_COMMIT_SUMMARY": "the bound Tx::note refuses past; an embedder sizes summaries by it",
}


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


class Guard:
    def __init__(self) -> None:
        self.errors: list[str] = []
        self.warnings: list[str] = []
        self.loc: dict[str, int] = {}
        # Core packages each package declares as a prod dependency.
        self.deps: dict[str, set[str]] = {}
        self.cycles: set[str] = set()
        # [workspace.dependencies], for entries a package inherits.
        self.workspace_deps: dict[str, object] = {}

    def error(self, where: str, msg: str) -> None:
        self.errors.append(f"{where}: {msg}")

    def warn(self, where: str, msg: str) -> None:
        self.warnings.append(f"{where}: {msg}")

    # -- manifests -----------------------------------------------------------
    def dependencies(self, manifest: dict, kinds: tuple[str, ...]) -> dict[str, dict]:
        """Declared dependencies keyed by real package name, not by their TOML key."""
        deps: dict[str, dict] = {}
        for table in [manifest, *manifest.get("target", {}).values()]:
            for kind in kinds:
                for key, spec in table.get(kind, {}).items():
                    package, resolved = self.resolve_dependency(key, spec)
                    deps[package] = resolved
        return deps

    def resolve_dependency(self, key: str, spec: object) -> tuple[str, dict]:
        """The package a dependency entry names, and its entry merged with the
        workspace entry it inherits."""
        entry = dict(spec) if isinstance(spec, dict) else {"version": spec}
        if entry.get("workspace") is True:
            inherited = self.workspace_deps.get(key, {})
            inherited = dict(inherited) if isinstance(inherited, dict) else {"version": inherited}
            features = [*inherited.get("features", []), *entry.get("features", [])]
            entry = {**inherited, **entry, "features": features}
        return str(entry.get("package", key)), entry

    def check_manifest(self, name: str, crate: pathlib.Path, courts: set[str]) -> None:
        where = f"crates/{name}/Cargo.toml"
        manifest = tomllib.loads((crate / "Cargo.toml").read_text())
        allowed, _ = CORE[name]
        prod = self.dependencies(manifest, ("dependencies", "build-dependencies"))
        every = self.dependencies(manifest, ("dependencies", "build-dependencies", "dev-dependencies"))
        self.deps[name] = {dep for dep in prod if dep in CORE}
        for dep in prod:
            if dep.startswith("worth-") and dep not in allowed:
                self.error(where, f"{dep} is not an allowed dependency of {name} (allowed: {sorted(allowed) or 'none'})")
        upstream = self.closure(name)
        for dep, spec in every.items():
            path = str(spec.get("path", ""))
            if dep in courts or "courts/" in path:
                self.error(where, f"core package depends on Tier-2 court {dep}")
            elif dep.startswith("worth-") and dep not in upstream:
                self.error(where, f"dev-dependency {dep} is not upstream of {name}")
            features = spec.get("features", [])
            if "serde_json" in dep:
                self.error(where, "serde_json is banned in the core")
            if name in DETERMINISTIC and ("serde" in dep or any("serde" in f for f in features)):
                self.error(where, f"serde ({dep}) is banned in packages 1-13")
            if dep in ("getrandom", "rand", "rand_core") and dep in prod and not self.has_kms(crate):
                self.error(where, f"{dep} is only allowed beside LocalKmsProvider")
        is_proc = bool(manifest.get("lib", {}).get("proc-macro"))
        if (name == PROC_MACRO) != is_proc:
            self.error(where, "only worth-macros is a proc-macro crate, and it must be one")
        check_package_lints(self, where, manifest)

    def check_userland(self, member: str) -> None:
        """A userland package imports only the consumer facades, never the core beneath them."""
        where = f"{member}/Cargo.toml"
        manifest = tomllib.loads((ROOT / member / "Cargo.toml").read_text())
        every = self.dependencies(manifest, ("dependencies", "build-dependencies", "dev-dependencies"))
        for dep in every:
            if "serde_json" in dep:
                self.error(where, "serde_json is banned behind the consumer facade")
            elif dep.startswith("worth-") and dep not in USERLAND_FACADE:
                self.error(where, f"userland package depends on {dep}; import only {sorted(USERLAND_FACADE)}")

    def closure(self, name: str) -> set[str]:
        seen: set[str] = set()
        todo = list(CORE[name][0])
        while todo:
            dep = todo.pop()
            if dep not in seen:
                seen.add(dep)
                todo.extend(CORE.get(dep, (frozenset(), 0))[0])
        return seen

    def has_kms(self, crate: pathlib.Path) -> bool:
        return any("LocalKmsProvider" in p.read_text() for p in (crate / "src").rglob("*.rs"))

    # -- sources -------------------------------------------------------------
    def check_crate(self, name: str, crate: pathlib.Path) -> None:
        src_files = sorted((crate / "src").rglob("*.rs"))
        self.loc[name] = sum(p.read_text().count("\n") for p in src_files)
        if self.loc[name] > CORE[name][1]:
            self.error(f"crates/{name}", f"{self.loc[name]} prod LOC exceeds the {CORE[name][1]} ceiling")
        for path in sorted(crate.rglob("*.rs")):
            if "target" in path.relative_to(crate).parts:
                continue
            lines = path.read_text().count("\n")
            if lines > MAX_FILE_LINES:
                self.error(self.rel(path), f"{lines} lines exceeds {MAX_FILE_LINES}")
        error_enums = 0
        for path in src_files:
            error_enums += self.check_source(name, crate, path)
        if name != PROC_MACRO and error_enums != 1:
            self.error(f"crates/{name}/src", f"{error_enums} public `Error` enums; exactly one is required")
        self.check_lib(name, crate)
        self.check_tests(crate)
        check_module_dag(self, crate)

    def rel(self, path: pathlib.Path) -> str:
        return str(path.relative_to(ROOT))

    def check_source(self, name: str, crate: pathlib.Path, path: pathlib.Path) -> int:
        raw = path.read_text()
        code = sanitize(raw)
        rel = self.rel(path)

        def each(pattern: str, msg: str, allow=lambda offset: False) -> None:
            for m in re.finditer(pattern, code):
                if not allow(m.start()):
                    self.error(f"{rel}:{line_of(code, m.start())}", msg)

        local = str(path.relative_to(crate))
        unsafe_exempt = (name, local) == UNSAFE_EXEMPT_FILE
        if not unsafe_exempt:
            each(r"\bunsafe\b|allow\s*\(\s*unsafe_code", "unsafe code is forbidden outside worth-store media/os_synchronization.rs")
        each(r"\bdyn\s+(?:::)?(?:\w+\s*::\s*)*Any\b", "`dyn Any` is banned")
        each(r"\b(?:std|core)\s*::\s*any\s*::\s*(?:\{[^}]*\bAny\b[^}]*\}|Any\b)", "`Any` erasure is banned")
        each(r"serde_json", "serde_json is banned in the core")
        each(r"\w*_for_test(?:s|ing)?\b", "`*_for_test` items are banned in non-test code")
        each(r"\bpub\s+mod\b", "`pub mod` is banned; re-export a curated surface")
        each(r"\bpub\s+use\b[^;]*\*", "glob `pub use` is banned")
        each(r"#\s*\[\s*test\s*\]", "tests live in tests/suite, not src")
        for m in re.finditer(r"\bcfg(?:_attr)?\s*\(", code):
            inner = code[m.end():matching(code, m.end() - 1, "(", ")")]
            if re.search(r"(?<![\w:])test\b", inner):
                self.error(f"{rel}:{line_of(code, m.start())}", "`cfg(test)` is banned in src")
        kms = self.impl_ranges(code, "LocalKmsProvider")
        inside = lambda ranges: (lambda offset: any(a <= offset <= b for a, b in ranges))
        check_os_time(self, rel, code)
        each(r"\b(?:getrandom|thread_rng|OsRng|from_entropy|from_os_rng)\b|\brand\s*::\s*random\b",
             "OS randomness is read only inside LocalKmsProvider", inside(kms))
        each(r"\b(?:HashMap|HashSet|hash_map|hash_set|hashbrown|RandomState)\b",
             "hash collections leak iteration order; use BTreeMap/BTreeSet or a sorted Vec")
        if name in DETERMINISTIC:
            each(r"\bserde\b|\b(?:Serialize|Deserialize)\b", "serde is banned in packages 1-13")
        check_global_state(self, rel, code)
        check_lint_attributes(self, rel, code)
        if name == PROC_MACRO:
            each(r"macro_rules", "worth-macros must not emit or define `macro_rules!`")
        self.check_macros(rel, code)
        self.check_traits(rel, raw, code)
        self.check_structs(rel, raw, code)
        self.check_fns(rel, code)
        for m in re.finditer(r"\bpub\s+(?:enum|struct)\s+(\w+Error)\b", code):
            self.error(f"{rel}:{line_of(code, m.start())}", f"`{m.group(1)}`: one public `Error` enum per crate")
        return len(re.findall(r"\bpub\s+enum\s+Error\b", code))

    def impl_ranges(self, code: str, ty: str) -> list[tuple[int, int]]:
        ranges = []
        for m in re.finditer(r"\bimpl\b[^{;]*?\b" + ty + r"\b[^{;]*\{", code):
            ranges.append((m.start(), matching(code, m.end() - 1)))
        return ranges

    def check_macros(self, rel: str, code: str) -> None:
        for m in re.finditer(r"\bmacro_rules!\s*(\w+)\s*\{", code):
            body = code[m.end():matching(code, m.end() - 1)]
            if re.search(r"\b" + m.group(1) + r"\s*!", body) and re.search(r":\s*tt\b", body):
                self.error(f"{rel}:{line_of(code, m.start())}", f"`{m.group(1)}!` is a recursive TT-muncher")

    def check_traits(self, rel: str, raw: str, code: str) -> None:
        for m in re.finditer(r"\bpub\s+trait\s+(\w+)", code):
            trait = m.group(1)
            if trait in SEAMS or marked(raw, m.start(), "v2-guard: law-trait"):
                continue
            self.error(f"{rel}:{line_of(code, m.start())}",
                       f"pub trait `{trait}` is neither a sanctioned seam nor marked `v2-guard: law-trait`")
        for m in re.finditer(r"\bdyn\s+((?:\w+\s*::\s*)*)(\w+)", code):
            trait = m.group(2)
            if trait not in SEAMS and trait not in DYN_STD and trait != "Any":
                self.error(f"{rel}:{line_of(code, m.start())}", f"`dyn {trait}` is not a sanctioned seam")

    def check_structs(self, rel: str, raw: str, code: str) -> None:
        for m in re.finditer(r"\bpub\s+struct\s+(\w+)", code):
            k = m.end()
            while code[k].isspace():
                k += 1
            if code[k] == "<":
                k = angle_end(code, k) + 1
            opener = re.compile(r"[({;]").search(code, k)
            if opener is None or opener.group() == ";":
                continue
            close = "}" if opener.group() == "{" else ")"
            body = code[opener.start() + 1:matching(code, opener.start(), opener.group(), close)]
            if any(re.match(r"(?:#\[[^\]]*\]\s*)*pub\s", f) for f in split_top(body)):
                if marked(raw, m.start(), "#[cfg(verus_keep_ghost)]"):
                    continue  # the verifier's view; compiled builds use another declaration
                if not marked(raw, m.start(), "v2-guard: plain-data"):
                    self.error(f"{rel}:{line_of(code, m.start())}",
                               f"`{m.group(1)}` has pub fields without `// v2-guard: plain-data`")

    def check_fns(self, rel: str, code: str) -> None:
        generic_impls = []
        for m in re.finditer(r"\bimpl\s*<", code):
            end = angle_end(code, m.end() - 1)
            if any(not g.startswith("'") for g in split_top(code[m.end():end])):
                brace = code.find("{", end)
                generic_impls.append((brace, matching(code, brace)))
        for m in re.finditer(r"(?P<attrs>(?:#\s*\[[^\]]*\]\s*)*)(?P<vis>pub\s+)?(?:(?:const|async|unsafe)\s+)*fn\s+(?P<name>\w+)", code):
            try:
                fn = Fn(code, m)
            except ValueError:
                continue
            where = f"{rel}:{line_of(code, m.start('name'))}"
            attrs, public = m.group("attrs"), bool(m.group("vis"))
            lines = fn.body_lines(code)
            if re.search(r"inline\s*\(\s*always\s*\)", attrs) and lines > INLINE_ALWAYS_BODY:
                self.error(where, f"#[inline(always)] on `{fn.name}` with a {lines}-line body (cap {INLINE_ALWAYS_BODY})")
            if not public:
                continue
            if len(fn.generics) > MAX_PUB_GENERICS:
                self.error(where, f"pub fn `{fn.name}` has {len(fn.generics)} generic params (cap {MAX_PUB_GENERICS})")
            if len(fn.args) > MAX_PUB_ARGS:
                self.error(where, f"pub fn `{fn.name}` has {len(fn.args)} positional args (cap {MAX_PUB_ARGS})")
            if re.search(r"#\s*\[\s*inline\s*\]", attrs) and lines > INLINE_PUB_BODY:
                self.warn(where, f"cross-crate #[inline] on pub fn `{fn.name}` with a {lines}-line body")
            generic = fn.type_generic() or any(a <= m.start() <= b for a, b in generic_impls)
            if generic and lines > INLINE_PUB_BODY:
                self.warn(where, f"generic pub fn `{fn.name}` has a {lines}-line body; keep it a thin wrapper over a non-generic inner fn")

    def check_lib(self, name: str, crate: pathlib.Path) -> None:
        lib = crate / "src/lib.rs"
        rel = self.rel(lib)
        raw = lib.read_text()
        if not any(form in raw for form in FORBID_FORMS):
            store_deny = name == UNSAFE_EXEMPT_FILE[0] and "#![deny(unsafe_code)]" in raw
            if not store_deny:
                self.error(rel, "crate root must `#![forbid(unsafe_code)]`")
        docs = [line.strip()[3:] for line in raw.splitlines() if line.strip().startswith("//!")]
        fence, block = None, None
        for line in docs:
            text = line.strip()
            if fence is None and text.startswith("```"):
                tag = text[3:]
                if tag in ("", "rust", "no_run", "rust,no_run") or tag.startswith("rust,") and "ignore" not in tag and "compile_fail" not in tag:
                    fence, block = text, []
            elif fence is not None and text.startswith("```"):
                break
            elif fence is not None and not line.strip().startswith("# ") and line.strip() != "#":
                block.append(line)
        if block is None:
            self.error(rel, "lib.rs needs a caller doc-test")
        elif not DOCTEST_LINES[0] <= len(block) <= DOCTEST_LINES[1]:
            self.error(rel, f"caller doc-test is {len(block)} lines; required {DOCTEST_LINES[0]}-{DOCTEST_LINES[1]}")

    def check_tests(self, crate: pathlib.Path) -> None:
        tests = crate / "tests"
        if not tests.exists():
            self.error(self.rel(crate), "Tier-1 tests live in tests/suite.rs")
            return
        for path in sorted(tests.iterdir()):
            if path.name not in ("suite.rs", "suite"):
                self.error(self.rel(path), "only tests/suite.rs and tests/suite/ are allowed")
        suite = tests / "suite.rs"
        if (tests / "suite").is_dir() and not re.search(r"\bmod\s+suite\s*\{", sanitize(suite.read_text())):
            self.error(self.rel(suite), "suite.rs must declare `mod suite { mod ...; }` inline")
        for path in sorted(tests.rglob("*.rs")):
            rel = self.rel(path)
            if path.stem != "suite" and BAD_TEST_NAME.search(path.stem):
                self.error(rel, f"test module `{path.stem}` is not named for a behaviour")
            code = sanitize(path.read_text())
            for m in re.finditer(r"#\s*\[\s*test\s*\]\s*(?:#\s*\[[^\]]*\]\s*)*fn\s+(\w+)", code):
                test = m.group(1)
                if BAD_TEST_NAME.search(test) or test.count("_") < 2:
                    self.error(f"{rel}:{line_of(code, m.start(1))}", f"test `{test}` is not named for a behaviour")

    def check_verus_shim(self) -> None:
        """The shim lives outside crates/ but compiles into packages 1-13, so it
        keeps their per-file rules."""
        shim = ROOT / VERUS_SHIM
        lines = shim.read_text().count("\n")
        if lines > MAX_FILE_LINES:
            self.error(VERUS_SHIM, f"{lines} lines exceeds {MAX_FILE_LINES}")
        self.check_source("worth-value", ROOT, shim)

    def check_mirrors(self) -> None:
        own = pathlib.Path(__file__).resolve()
        for top in ("crates", "courts", "proofs", "tools"):
            for path in sorted((ROOT / top).rglob("*")) if (ROOT / top).exists() else []:
                if not path.is_file() or path.resolve() == own or "target" in path.parts or ".lake" in path.parts:
                    continue
                try:
                    text = path.read_text()
                except (UnicodeDecodeError, OSError):
                    continue
                if MIRROR in text:
                    self.error(self.rel(path), f"`{MIRROR}` pins are banned; prove inline or check executable vectors")

    def run(self) -> int:
        root = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
        workspace = root["members"]
        self.workspace_deps = root.get("dependencies", {})
        check_workspace_lints(self, root)
        courts = {pathlib.Path(m).name for m in workspace if m.startswith("courts/")}
        for member in workspace:
            name = pathlib.Path(member).name
            if member.startswith("courts/"):
                continue
            if member == f"packages/{name}":
                self.check_userland(member)
                continue
            if member != f"crates/{name}" or name not in CORE:
                self.error(member, "workspace member is neither a core package in crates/, a userland package in packages/ nor a court in courts/")
        for crate in sorted((ROOT / "crates").iterdir()):
            if not (crate / "Cargo.toml").exists():
                continue
            if crate.name not in CORE:
                self.error(self.rel(crate), "not a core package")
                continue
            if f"crates/{crate.name}" not in workspace:
                self.error(self.rel(crate), "core package is not a workspace member")
            self.check_manifest(crate.name, crate, courts)
            self.check_crate(crate.name, crate)
        self.check_verus_shim()
        self.check_mirrors()
        check_dead_exports(self)
        for line in self.warnings:
            print(f"warning: {line}")
        for line in self.errors:
            print(f"error: {line}")
        print(f"v2_guard: {len(self.loc)} core packages, {sum(self.loc.values())} prod LOC, "
              f"{len(self.errors)} errors, {len(self.warnings)} warnings")
        return 1 if self.errors else 0

    def table(self) -> None:
        print("| # | package | prod LOC | ceiling | Blast LOC |\n|---|---|---:|---:|---:|")
        for index, (name, (_, ceiling)) in enumerate(CORE.items(), 1):
            if name in self.loc:
                print(f"| {index} | {name} | {self.loc[name]:,} | {ceiling:,} | {self.blast(name):,} |")
        total = sum(c for _, c in CORE.values())
        print(f"| | **total** | **{sum(self.loc.values()):,}** | {total:,} | |")

    # -- rebuild cost --------------------------------------------------------
    def dependents(self, name: str) -> set[str]:
        """Every present package that depends on `name`, transitively."""
        seen: set[str] = set()
        todo = [name]
        while todo:
            upstream = todo.pop()
            for package, deps in self.deps.items():
                if upstream in deps and package not in seen:
                    seen.add(package)
                    todo.append(package)
        return seen

    def blast(self, name: str) -> int:
        return self.loc.get(name, 0) + sum(self.loc.get(package, 0) for package in self.dependents(name))

    def critical_path(self) -> tuple[list[str], list[str]]:
        """The deepest dependency chain by package count, and by prod LOC.
        A dependency cycle (already refused by the DAG check) is reported
        and cut where it closes, so the walk always ends."""
        deepest: dict[str, list[str]] = {}
        heaviest: dict[str, list[str]] = {}

        def walk(name: str, best: dict[str, list[str]], weight, active: set[str]) -> list[str]:
            if name in active:
                self.cycles.add(name)
                return []
            if name not in best:
                active.add(name)
                below = [walk(dep, best, weight, active) for dep in sorted(self.deps.get(name, ())) if dep in self.loc]
                active.discard(name)
                best[name] = max(below, key=weight, default=[]) + [name]
            return best[name]

        loc = lambda path: sum(self.loc[package] for package in path)
        by_depth = max((walk(name, deepest, len, set()) for name in self.loc), key=len, default=[])
        by_loc = max((walk(name, heaviest, loc, set()) for name in self.loc), key=loc, default=[])
        return by_depth, by_loc

    def blast_radius(self) -> int:
        print("| package | prod LOC | dependents | Blast LOC |\n|---|---:|---:|---:|")
        for name in CORE:
            if name in self.loc:
                print(f"| {name} | {self.loc[name]:,} | {len(self.dependents(name))} | {self.blast(name):,} |")
        by_depth, by_loc = self.critical_path()
        heaviest = sum(self.loc[package] for package in by_loc)
        print(f"critical path (depth): {' -> '.join(by_depth)} ({len(by_depth)} packages)")
        print(f"critical path (LOC): {' -> '.join(by_loc)} ({heaviest:,} prod LOC)")
        for name in sorted(self.cycles):
            print(f"error: dependency cycle through {name}")
        return 1 if self.cycles else 0


def main() -> int:
    guard = Guard()
    check_rows_and_capabilities(guard)
    check_host_shadow_state(guard)
    check_fenced_reads(guard)
    check_disclosed_fields(guard)
    status = guard.run()
    if "--table" in sys.argv[1:]:
        guard.table()
    if "--blast-radius" in sys.argv[1:]:
        status |= guard.blast_radius()
    return status



# -- typed rows, sealed security structs and capability proofs ---------------
# Each rule runs on sanitized source, so prose and literals may name what code
# may not do. Rule A keeps worth-relational's positional row layouts inside
# its codec module; rule B keeps every security field of the designated
# structs, and every field of each `*StageSpec`/`*GateSpec`, named at each
# construction and destructuring, and bars those specs from `Default`; rule C keeps capability proofs minted
# by their issuer, at its own clock; rule D bans pointer-address identity,
# which a freed and reallocated object silently inherits.

RELATIONAL_SRC = ROOT / "crates/worth-relational/src"
ROW_CODEC = RELATIONAL_SRC / "rows/codec"
RAW_CELL = re.compile(r"\.cell\(\)\s*(?:\.get\s*\(|\[)")
SEALED_STRUCTS = ("GrantRow", "BranchSharingRow", "DirectoryRow", "FreshAuthProof")
# Lifecycle stage and gate specs are sealed by name: every field is named at
# every construction and destructuring, and none has a `Default` to hide one.
SEALED_SPEC = r"\w*(?:StageSpec|GateSpec)"
SEALED_NAME = re.compile(r"\b(" + "|".join(SEALED_STRUCTS) + "|" + SEALED_SPEC + r")\s*\{")
SPEC_DERIVE = re.compile(
    r"((?:#\s*\[[^\]]*\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?struct\s+(" + SEALED_SPEC + r")\b")
SPEC_DEFAULT_IMPL = re.compile(
    r"\bimpl\b[^{;]*?\bDefault\s+for\s+(?:\w+\s*::\s*)*(" + SEALED_SPEC + r")\b")
CAPABILITY = re.compile(r"^(?:(?:Result|Option)\s*<\s*)?(?:\w+\s*::\s*)*(\w+(?:Proof|Receipt|Token))\b")
BORROWED_TRAIT = re.compile(r"&\s*(?:'\w+\s+)?(?:mut\s+)?(?:impl|dyn)\b")
CALLER_CLOCK = re.compile(r":.*\b(?:Instant|Timestamp)\b", re.S)
ADDRESS_IDENTITY = re.compile(
    r"\b(?:Arc|Rc)\s*::\s*as_ptr\b|\bptr\s*::\s*(?:addr_eq|from_ref|from_mut)\b"
    r"|\b(?:Arc|Rc|Box)\s*::\s*into_raw\b|\baddr_of(?:_mut)?\s*!"
    r"|&\s*raw\s+(?:const|mut)\b|\bas\s+\*\s*(?:const|mut)\b")
# Existing uses, each pinned to its count. worth-ptree prints an address in
# `Debug` only, and never keys anything by it. Caches key by structure or an
# owned id, never by address, so no cache file is listed here.
ADDRESS_ALLOWED = {
    "crates/worth-ptree/src/store.rs": 1,
}


def impl_owners(code: str) -> list[tuple[int, int, str]]:
    """Every impl block's span and the type it implements for."""
    owners = []
    for m in re.finditer(r"\bimpl\b", code):
        k = m.end()
        while k < len(code) and code[k].isspace():
            k += 1
        if code.startswith("<", k):
            k = angle_end(code, k) + 1
        brace, semi = code.find("{", k), code.find(";", k)
        if brace < 0 or 0 <= semi < brace:
            continue
        target = re.split(r"\bfor\b", re.split(r"\bwhere\b", code[k:brace])[0])[-1]
        name = re.search(r"(\w+)\s*(?:<.*)?$", target.strip(), re.S)
        owners.append((brace, matching(code, brace), name.group(1) if name else ""))
    return owners


def check_raw_cells(guard: Guard) -> None:
    for path in sorted(RELATIONAL_SRC.rglob("*.rs")):
        if ROW_CODEC in path.parents:
            continue
        code = sanitize(path.read_text())
        for m in RAW_CELL.finditer(code):
            guard.error(f"{guard.rel(path)}:{line_of(code, m.start())}",
                        "raw positional system-row access (`.cell().get(` / `.cell()[`); "
                        "decode the typed row in worth-relational/src/rows/codec/")


def check_sealed_structs(guard: Guard, code: str, rel: str) -> None:
    for m in SPEC_DERIVE.finditer(code):
        if re.search(r"\bderive\s*\([^)]*\bDefault\b", m.group(1)):
            guard.error(f"{rel}:{line_of(code, m.start(2))}",
                        f"`{m.group(2)}` must not implement `Default`; a defaulted field is a "
                        "decision no caller made")
    for m in SPEC_DEFAULT_IMPL.finditer(code):
        guard.error(f"{rel}:{line_of(code, m.start())}",
                    f"`{m.group(1)}` must not implement `Default`; a defaulted field is a "
                    "decision no caller made")
    for m in SEALED_NAME.finditer(code):
        before = code[max(0, m.start() - 48):m.start()]
        if re.search(r"(?:\b(?:struct|enum|impl|for|trait)|->)\s*$", before):
            continue
        brace = m.end() - 1
        if any(part.startswith("..") for part in split_top(code[brace + 1:matching(code, brace)])):
            guard.error(f"{rel}:{line_of(code, m.start())}",
                        f"`{m.group(1)} {{ .. }}` hides fields; name every field so a new "
                        "security field is a compile error here")


def check_capabilities(guard: Guard, name: str, crate: pathlib.Path, path: pathlib.Path, code: str) -> None:
    owners = impl_owners(code)
    local = str(path.relative_to(crate))
    for m in re.finditer(r"\bpub\s+(?:(?:const|async|unsafe)\s+)*fn\s+(?P<name>\w+)", code):
        try:
            fn = Fn(code, m)
        except ValueError:
            continue
        close = matching(code, code.index("(", m.end()), "(", ")")
        end = fn.body[0] if fn.body else code.find(";", close)
        signature = re.split(r"\bwhere\b", code[close + 1:end])[0]
        if "->" not in signature:
            continue
        owner = next((ty for a, b, ty in owners if a < m.start() < b), "")
        returned = re.sub(r"\bSelf\b", owner, signature.split("->", 1)[1].strip())
        capability = CAPABILITY.match(returned)
        if not capability:
            continue
        where = f"{guard.rel(path)}:{line_of(code, m.start('name'))}"
        receiverless = len(fn.args) == len(fn.params)
        if receiverless and any(BORROWED_TRAIT.search(arg) for arg in fn.args):
            guard.error(where, f"`{fn.name}` mints `{capability.group(1)}` from a borrowed trait argument "
                               "without a receiver; mint it on its issuer's `&self`")
        if fn.name in ("issue", "mint") and any(CALLER_CLOCK.search(arg) for arg in fn.args):
            guard.error(where, f"`{fn.name}` mints `{capability.group(1)}` at a caller-supplied instant; "
                               "the issuer reads its own clock")


def check_address_identity(guard: Guard, path: pathlib.Path, code: str) -> None:
    rel = guard.rel(path)
    found = [m.start() for m in ADDRESS_IDENTITY.finditer(code)]
    if len(found) <= ADDRESS_ALLOWED.get(rel, 0):
        return
    for offset in found:
        guard.error(f"{rel}:{line_of(code, offset)}",
                    "pointer-address identity is banned: a freed object's address names the next "
                    "one allocated there; key by content or an owned id")


def check_rows_and_capabilities(guard: Guard) -> None:
    check_raw_cells(guard)
    for crate in sorted((ROOT / "crates").iterdir()):
        if crate.name not in CORE or not (crate / "src").is_dir():
            continue
        for path in sorted((crate / "src").rglob("*.rs")):
            code = sanitize(path.read_text())
            check_sealed_structs(guard, code, guard.rel(path))
            check_capabilities(guard, crate.name, crate, path, code)
            check_address_identity(guard, path, code)


# -- OS time, global state, module DAG and lint configuration ----------------
# Each source rule runs on sanitized source. OS time and sleep live in one
# adapter at a pinned count; process-global mutable state is banned, since it
# is shared fate between every caller and test in a process; a package's
# top-level modules form a DAG, so each is a layer that can be read, moved or
# split on its own; and the lint configuration checks itself (Iteration Law
# 19): the workspace denies the lints below, every package inherits them, and
# no source attribute re-opens one.

OS_TIME = re.compile(r"\b(?:SystemTime|Instant)\s*::\s*(?:now|elapsed)\b")
# `elapsed()` reads the OS clock too (`Instant::now() - self`, `SystemTime::now()
# .duration_since(self)`), so a method call `.elapsed()` is OS time when its
# receiver is a time value. Without types, the heuristic is lexical and
# deliberately narrow, so an unrelated `fn elapsed(&self)` on any other type
# is never reported. The receiver is the postfix expression right before
# `.elapsed(` (identifiers, `::`, `.`, `?` and balanced `(..)`/`[..]`), and it
# is a time value when either
#   - its text names `SystemTime`, `Instant` or `UNIX_EPOCH`
#     (`Instant::now().elapsed()`, `SystemTime::UNIX_EPOCH.elapsed()`,
#     `(UNIX_EPOCH + d).elapsed()`), or
#   - it is a plain name or `self.name` that the same file binds to a time
#     value: annotated `name: Instant`/`SystemTime` (a field, parameter or
#     `let`, optionally `&`/`std::time::`-qualified) or `let name = ..` whose
#     initializer names one of the three.
# Its documented blind spots: a time value that reaches the call through a
# closure parameter, a function's return value or another file's binding.
TIME_TOKEN = re.compile(r"\b(?:SystemTime|Instant|UNIX_EPOCH)\b")
ELAPSED_CALL = re.compile(r"\.\s*(elapsed)\s*\(")
TIME_TYPE = r"&?\s*(?:mut\s+)?(?:(?:std|core)\s*::\s*time\s*::\s*)?(?:SystemTime|Instant)\b"
OS_SLEEP = re.compile(r"\bthread\s*::\s*(?:sleep\b|\{[^}]*\bsleep\b)")
BARE_SLEEP = re.compile(r"(?<![\w:.])sleep\s*\(")
# The OS clock adapter, each pinned to its count of OS time and sleep calls:
# `Instant::now` (the monotonic origin), `origin.elapsed()` (each monotonic
# read) and `SystemTime::now`, all inside `impl .. SystemClock`.
OS_CLOCK_ADAPTER = {
    "crates/worth-value/src/clock.rs": 3,
}
STATIC_ITEM = re.compile(r"(?<!')\bstatic\s+(mut\s+)?(\w+)\s*:")
# Interior mutability a `static` may not hold. `OnceLock` and `OnceCell` are
# here because whoever calls `set`/`get_or_init` first decides the value, so a
# static one is a registry; a `LazyLock` of plain data is fixed by its code.
GLOBAL_MUTABLE = re.compile(
    r"\b(?:Mutex|RwLock|ReentrantMutex|Condvar|RefCell|Cell|UnsafeCell|SyncUnsafeCell"
    r"|OnceCell|OnceLock|AtomicPtr)\b")
MODULE_PATH = re.compile(r"(?<![\w:$])(?:\$crate|crate)\s*::\s*|(?<![\w:])(?:self\s*::\s*)?(?:super\s*::\s*)+")
INLINE_MOD = re.compile(r"(?<![\w])mod\s+(\w+)\s*\{")
WORD = re.compile(r"\w+")
CLIPPY_DENY = (
    "as_conversions", "unwrap_used", "expect_used", "panic", "todo", "unimplemented",
    "indexing_slicing", "wildcard_enum_match_arm", "let_underscore_must_use",
    "result_unit_err", "dbg_macro", "print_stdout", "print_stderr")
# Groups that hold a denied lint: allowing one re-opens it.
CLIPPY_DENY_GROUPS = ("all", "style", "restriction")
# Verus erases this cast check only under its own cfg; compiled builds keep it.
LINT_NOOP = "cfg_attr(verus_keep_ghost,allow(clippy::as_conversions))"


def receiver(code: str, dot: int) -> str:
    """The postfix expression a method call at `dot` (its `.`) applies to,
    across a method chain split over lines."""
    k = dot
    while k > 0:
        c = code[k - 1]
        if c in ")]":
            opener = "(" if c == ")" else "["
            depth, j = 0, k - 1
            while j > 0 and not (code[j] == opener and depth == 1):
                depth += (code[j] == c) - (code[j] == opener)
                j -= 1
            k = j
        elif c.isalnum() or c in "_.?:":
            k -= 1
        elif c.isspace():
            gap = k - 1
            while gap > 0 and code[gap - 1].isspace():
                gap -= 1
            if code[k:k + 1] not in (".", ":") and code[gap - 1:gap] not in (".", ":"):
                break
            k = gap
        else:
            break
    return code[k:dot].strip()


def time_bindings(code: str) -> set[str]:
    """Names the file binds to an `Instant`/`SystemTime` value."""
    names = {m.group(1) for m in re.finditer(r"\b(\w+)\s*:\s*" + TIME_TYPE, code)}
    for m in re.finditer(r"\blet\s+(?:mut\s+)?(\w+)\s*(?::[^=;]*)?=([^;]*);", code):
        if TIME_TOKEN.search(m.group(2)):
            names.add(m.group(1))
    return names


def os_elapsed(code: str) -> list[int]:
    """Each `.elapsed()` call whose receiver is a time value (see TIME_TOKEN)."""
    found, bound = [], None
    for m in ELAPSED_CALL.finditer(code):
        recv = receiver(code, m.start())
        name = re.fullmatch(r"(?:self\s*\.\s*)?(\w+)", recv.strip())
        if TIME_TOKEN.search(recv):
            found.append(m.start(1))
        elif name:
            bound = time_bindings(code) if bound is None else bound
            if name.group(1) in bound:
                found.append(m.start(1))
    return found


def check_os_time(guard: Guard, rel: str, code: str) -> None:
    sleeps = [m.start() for m in OS_SLEEP.finditer(code)]
    if sleeps:
        sleeps += [m.start() for m in BARE_SLEEP.finditer(code)]
    times = [m.start() for m in OS_TIME.finditer(code)] + os_elapsed(code)
    calls = sorted(set(sleeps + times))
    pin = OS_CLOCK_ADAPTER.get(rel)
    clock = guard.impl_ranges(code, "SystemClock")
    for offset in calls:
        where = f"{rel}:{line_of(code, offset)}"
        if pin is not None and len(calls) > pin:
            guard.error(where, f"{len(calls)} OS time/sleep calls exceed the clock adapter's pin of {pin}; "
                               "read time through `Clock`")
        elif offset in sleeps:
            guard.error(where, "`thread::sleep` waits on OS time; wait on an injected `Clock` or event")
        elif pin is None or not any(a <= offset <= b for a, b in clock):
            guard.error(where, "OS time is read only inside the SystemClock impl in the OS clock adapter "
                               f"({', '.join(OS_CLOCK_ADAPTER)})")


def static_type(code: str, k: int) -> str:
    """The declared type of a `static`, from after its `:` to its `=` or `;`."""
    depth, start = 0, k
    while k < len(code):
        if code.startswith("->", k):
            k += 2
            continue
        c = code[k]
        if c in "<([{":
            depth += 1
        elif c in ">)]}":
            depth -= 1
        elif c in "=;" and depth <= 0:
            break
        k += 1
    return code[start:k]


def check_global_state(guard: Guard, rel: str, code: str) -> None:
    advice = "own the state in a value the caller passes (only Atomic integer counters may be static)"
    for m in STATIC_ITEM.finditer(code):
        where = f"{rel}:{line_of(code, m.start())}"
        if m.group(1):
            guard.error(where, f"`static mut {m.group(2)}` is global mutable state; {advice}")
            continue
        held = GLOBAL_MUTABLE.search(static_type(code, m.end()))
        if held:
            guard.error(where, f"static `{m.group(2)}` holds `{held.group()}`, global mutable state; {advice}")
    for m in re.finditer(r"\blazy_static\s*!", code):
        guard.error(f"{rel}:{line_of(code, m.start())}", f"`lazy_static!` is global mutable state; {advice}")


def check_lint_attributes(guard: Guard, rel: str, code: str) -> None:
    for m in re.finditer(r"#\s*!?\s*\[", code):
        open_ = m.end() - 1
        body = code[open_ + 1:matching(code, open_, "[", "]")]
        if re.sub(r"\s+", "", body) == LINT_NOOP:
            continue
        for level in re.finditer(r"\b(allow|expect|warn)\s*\(", body):
            inner = body[level.end():matching(body, level.end() - 1, "(", ")")]
            for lint in re.finditer(r"\bclippy\s*::\s*(\w+)", inner):
                if lint.group(1) in CLIPPY_DENY or lint.group(1) in CLIPPY_DENY_GROUPS:
                    guard.error(f"{rel}:{line_of(code, open_ + 1 + level.end() + lint.start())}",
                                f"`{level.group(1)}(clippy::{lint.group(1)})` re-opens a workspace-denied "
                                "lint; fix the code instead")


def check_workspace_lints(guard: Guard, workspace: dict) -> None:
    clippy = workspace.get("lints", {}).get("clippy", {})
    for lint in CLIPPY_DENY:
        value = clippy.get(lint)
        level = value.get("level") if isinstance(value, dict) else value
        if level not in ("deny", "forbid"):
            found = "missing" if level is None else f'"{level}"'
            guard.error("Cargo.toml", f'[workspace.lints.clippy] {lint} must be "deny" (found {found})')


def check_package_lints(guard: Guard, where: str, manifest: dict) -> None:
    if manifest.get("lints", {}).get("workspace") is not True:
        guard.error(where, "`[lints] workspace = true` is required; the workspace lint levels apply to every package")


def module_path(src: pathlib.Path, path: pathlib.Path) -> list[str]:
    """The module path a source file declares, relative to the crate root."""
    parts = list(path.relative_to(src).with_suffix("").parts)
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
    depth, names = 0, set()
    level = [0] * (len(code) + 1)
    for k, c in enumerate(code):
        level[k] = depth
        depth += c == "{"
        depth -= c == "}"
    for m in TOP_ITEM.finditer(code):
        if level[m.start()] == 0:
            names.add(m.group(1))
    for m in re.finditer(r"\bpub\b(?:\s*\([^)]*\))?\s+use\s+([^;]*);", code):
        if level[m.start()] == 0:
            names |= {name for _, name in flatten_use(m.group(1)) if name != "*"}
    return names


def lib_reexports(src: pathlib.Path, tops: set[str], package: str) -> dict[str, str]:
    """Each name the crate root binds with a `use` (any visibility: a child
    module reaches a private root import too) to the top-level module that
    owns it, so `crate::Name` is an edge to that module. A glob binds every
    name the module path exposes."""
    root = next((src / f for f in ("lib.rs", "main.rs") if (src / f).is_file()), None)
    if root is None:
        return {}
    owners: dict[str, str] = {}
    for tree in use_trees(sanitize(root.read_text())):
        for segments, name in flatten_use(tree):
            while segments and segments[0] in ("crate", "self"):
                segments = segments[1:]
            if not segments or segments[0] not in tops:
                continue
            if name == "*":
                target = module_file(src, segments)
                files = [target] if target else sorted(src.joinpath(segments[0]).rglob("*.rs"))
                for path in files:
                    for exposed in public_names(sanitize(path.read_text())):
                        owners.setdefault(exposed, segments[0])
            elif name != "_" and name != segments[0]:
                owners[name] = segments[0]
    # The exemption covers the crate's own `error` enum alone: an `Error` the
    # root re-exports from any other module is an ordinary edge.
    if package in ERROR_EDGE_EXEMPT and owners.get("Error") == "error":
        del owners["Error"]
    return owners


def module_edges(src: pathlib.Path, tops: set[str], path: pathlib.Path, code: str,
                 reexports: dict[str, str] | None = None):
    """Each (target top-level module, offset) a file under one top-level module
    names, directly or through a name the crate root re-exports."""
    reexports = reexports or {}
    file_path = module_path(src, path)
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
            yield rest[0], m.start()
            continue
        for head, offset in heads:
            if head in tops:
                yield head, offset
            elif head in reexports:
                yield reexports[head], offset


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
    tops = {p.stem for p in src.glob("*.rs") if p.stem not in ("lib", "main")}
    tops |= {p.name for p in src.iterdir() if p.is_dir() and any(p.rglob("*.rs"))}
    reexports = lib_reexports(src, tops, crate.name)
    # (from, to) -> the first place the edge appears, as `file:line` under src/.
    seen: dict[tuple[str, str], str] = {}
    for path in sorted(src.rglob("*.rs")):
        own = module_path(src, path)
        if not own:
            continue
        code = sanitize(path.read_text())
        for target, offset in module_edges(src, tops, path, code, reexports):
            if target != own[0]:
                seen.setdefault((own[0], target), f"{path.relative_to(src)}:{line_of(code, offset)}")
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
    lib = ROOT / "crates" / EXPORTER / "src/lib.rs"
    consumer = ROOT / "crates" / EXPORT_CONSUMER / "src"
    if not lib.is_file() or not consumer.is_dir():
        return
    code = sanitize(lib.read_text())
    exported: dict[str, int] = {}
    for m in re.finditer(r"\bpub\b(?:\s*\([^)]*\))?\s+use\s+([^;]*);", code):
        for _, name in flatten_use(m.group(1)):
            if name not in ("*", "_"):
                exported.setdefault(name, line_of(code, m.start()))
    named = set()
    for path in sorted(consumer.rglob("*.rs")):
        # A name after `::` is a variant or item of something else, unless
        # the path is the exporter's own.
        code = sanitize(path.read_text())
        named |= set(re.findall(r"(?<!::)\b(\w+)\b", code))
        named |= set(re.findall(r"\bworth_relational::(\w+)\b", code))
    rel = guard.rel(lib)
    for name, line in sorted(exported.items()):
        if name not in named and name not in DEAD_EXPORT_ALLOW:
            guard.error(f"{rel}:{line}", f"`{name}` is re-exported but {EXPORT_CONSUMER} never names it; "
                        "drop the export or list it in DEAD_EXPORT_ALLOW with its reason")
    for name in sorted(DEAD_EXPORT_ALLOW):
        if name not in exported:
            guard.error(rel, f"DEAD_EXPORT_ALLOW lists `{name}`, which is not re-exported; drop it from the list")
        elif name in named:
            guard.error(rel, f"DEAD_EXPORT_ALLOW lists `{name}`, which {EXPORT_CONSUMER} now names; drop it from the list")



# -- the host keeps no second record of spine truth --------------------------
# Rule E: every durable record the front door keeps itself (a `HostRecord`
# space) is listed application-level host metadata; none may shadow what the
# spine owns (authority, postures, keyed-run receipts, schedule owners,
# effects, reconciliation), which the spine keeps atomically with the rows
# it decides. Rule F: the front door reads the spine through one door,
# `Core::open_view` (and `Core::posture`) in `home/fenced.rs`, so every view
# and the posture it was disclosed under come from one root, and opens an
# authenticated transaction through one door, `Core::open_tx` in
# `home/mod.rs`. Rule G: a `DisclosedField` is made only by worth-authz's
# disclosure; every other crate matches on one, never builds one.

HOST_SRC = ROOT / "crates/worth-query-host/src"
# Every `SPACE` item, whatever its type spelling; its initializer must be one
# plain string literal, so no macro or constant can hide the space it names.
HOST_RECORD_SPACE = re.compile(r"\b(?:const|static)\s+SPACE\b\s*:[^=;]*=\s*([^;]*);")
PLAIN_LITERAL = re.compile(r'"([^"\\]*)"')
HOST_METADATA: dict[str, str] = {
    "worth.host.compute-checkpoint": "a managed compute job's own resumable progress",
    "worth.host.history-line": "the history tree's named lines",
    "worth.host.bookmark": "bookmarks a user placed on history",
    "worth.host.history-boundary": "where a history line's retained steps begin",
    "worth.host.branch-name": "a branch's human name; the spine names branches by id",
    "worth.host.blob-lease": "which principal started an upload; the store keeps the lease itself",
}
SHADOWED_TRUTH = re.compile(
    r"posture|authority|grant|principal|member|protect|receipt|keyed|schedul|owner|effect|reconcil")
FENCED_READ_FILE = "home/fenced.rs"
DIRECT_SPINE_READ = re.compile(r"\brel\s*\.\s*(?:view|posture)\s*\(")
WRITE_DOOR_FILE = "home/mod.rs"
AUTHENTICATED_BEGIN = re.compile(r"\brel\s*\.\s*begin\s*\([^;]*?\bSome\s*\(")
DISCLOSED_VARIANT = re.compile(r"\bDisclosedField\s*::\s*(?:Value|Withheld|Redacted|Revealable)\b")
DISCLOSURE_OWNER = "worth-authz"


def check_host_shadow_state(guard: Guard) -> None:
    for path in sorted(HOST_SRC.rglob("*.rs")):
        raw = path.read_text()
        code = sanitize(raw)
        for m in HOST_RECORD_SPACE.finditer(raw):
            if not code.startswith(("const", "static"), m.start()):
                continue
            where = f"{guard.rel(path)}:{line_of(code, m.start())}"
            literal = PLAIN_LITERAL.fullmatch(m.group(1).strip())
            if literal is None:
                guard.error(where, "a host record's `SPACE` must be one plain string literal, never a macro "
                            "or another constant, so the shadow-state check sees the space it names")
                continue
            space = literal.group(1)
            if SHADOWED_TRUTH.search(space):
                guard.error(where, f"host record `{space}` is durable host shadow state of what the spine owns "
                            "(authority, posture, receipts, schedule owners, effects); read it from worth-relational")
            elif space not in HOST_METADATA:
                guard.error(where, f"host record `{space}` is not listed application-level host metadata; "
                            "list it in HOST_METADATA with its reason, or keep the truth in worth-relational")
    for space in sorted(HOST_METADATA):
        if SHADOWED_TRUTH.search(space):
            guard.error("tools/v2_guard.py", f"HOST_METADATA lists `{space}`, which names spine-owned truth")


def check_fenced_reads(guard: Guard) -> None:
    for path in sorted(HOST_SRC.rglob("*.rs")):
        if path.relative_to(HOST_SRC).as_posix() == FENCED_READ_FILE:
            continue
        code = sanitize(path.read_text())
        for m in DIRECT_SPINE_READ.finditer(code):
            guard.error(f"{guard.rel(path)}:{line_of(code, m.start())}",
                        "reads a spine view or posture outside `Core::open_view`; take the view and the "
                        "posture it was disclosed under from the one choke point in home/fenced.rs")
        if path.relative_to(HOST_SRC).as_posix() == WRITE_DOOR_FILE:
            continue
        for m in AUTHENTICATED_BEGIN.finditer(code):
            guard.error(f"{guard.rel(path)}:{line_of(code, m.start())}",
                        "opens an authenticated spine transaction outside `Core::open_tx`; writes take the "
                        "one write door in home/mod.rs")


def matched_not_built(code: str, end: int) -> bool:
    """Whether the `DisclosedField` variant ending at `end` is a pattern: it
    is followed (past its own fields and closing brackets) by a match arm,
    an alternative, a guard or a `let` binding, or preceded on its line by a
    `let` or `matches!`."""
    start = code.rfind("\n", 0, end) + 1
    if re.search(r"\blet\b|\bmatches!\s*\(", code[start:end]):
        return True
    i, n = end, len(code)
    if i < n and code[i] == "(":
        depth = 0
        while i < n:
            depth += {"(": 1, ")": -1}.get(code[i], 0)
            i += 1
            if depth == 0:
                break
    while i < n and code[i] in " \t\n),":
        i += 1
    rest = code[i:i + 3]
    return rest.startswith(("=>", "|", "if ")) or (rest.startswith("=") and not rest.startswith("=="))


def check_disclosed_fields(guard: Guard) -> None:
    for path in sorted((ROOT / "crates").glob("*/src/**/*.rs")):
        if path.relative_to(ROOT / "crates").parts[0] == DISCLOSURE_OWNER:
            continue
        code = sanitize(path.read_text())
        for m in DISCLOSED_VARIANT.finditer(code):
            if not matched_not_built(code, m.end()):
                guard.error(f"{guard.rel(path)}:{line_of(code, m.start())}",
                            "builds a `DisclosedField` outside worth-authz; take it from the one disclosure "
                            "(`RowDisclosure`, `DisclosedOptional::into_field`), never decide a field here")

if __name__ == "__main__":
    sys.exit(main())
