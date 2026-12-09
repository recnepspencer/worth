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
"""

from __future__ import annotations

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
    "worth-macros": (frozenset(), 10_000),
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
MAX_PUB_GENERICS = 6
MAX_PUB_ARGS = 6
INLINE_ALWAYS_BODY = 15
INLINE_PUB_BODY = 25
DOCTEST_LINES = (10, 20)
UNSAFE_EXEMPT_FILE = ("worth-store", "src/os_synchronization.rs")
FORBID_FORMS = (
    "#![forbid(unsafe_code)]",
    "#![cfg_attr(not(verus_keep_ghost), forbid(unsafe_code))]",
)
BAD_TEST_NAME = re.compile(
    r"(^|_)(r\d+|round_?\d+|hardening\w*|fix_?\d+|misc|smoke|sanity|basic|works|wip|tmp|todo"
    r"|issue_?\d+|pr_?\d+|ticket_?\d+|bug_?\d+|regression_?\d+)($|_)|^test_|_\d+$")
MIRROR = "proof" + "-mirror:"


def sanitize(text: str) -> str:
    """Blank comments and literal contents, keeping every newline and offset."""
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
        elif (m := re.compile(r'b?r(#*)"').match(text, i)) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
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

    def error(self, where: str, msg: str) -> None:
        self.errors.append(f"{where}: {msg}")

    def warn(self, where: str, msg: str) -> None:
        self.warnings.append(f"{where}: {msg}")

    # -- manifests -----------------------------------------------------------
    def dependencies(self, manifest: dict, kinds: tuple[str, ...]) -> dict[str, object]:
        """Dependencies keyed by the package they resolve to, so a rename
        (`store = { package = "worth-store" }`, directly or through a
        workspace dependency) cannot hide one."""
        tables: list[dict] = [manifest.get(kind, {}) for kind in kinds]
        for target in manifest.get("target", {}).values():
            tables.extend(target.get(kind, {}) for kind in kinds)
        workspace = tomllib.loads((ROOT / "Cargo.toml").read_text()).get("workspace", {})
        shared = workspace.get("dependencies", {})
        deps: dict[str, object] = {}
        for table in tables:
            for dep, spec in table.items():
                package = dep
                if isinstance(spec, dict):
                    inherited = shared.get(dep, {}) if spec.get("workspace") else {}
                    if isinstance(inherited, dict):
                        package = inherited.get("package", package)
                    package = spec.get("package", package)
                deps[package] = spec
        return deps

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
            path = spec.get("path", "") if isinstance(spec, dict) else ""
            if dep in courts or "courts/" in path:
                self.error(where, f"core package depends on Tier-2 court {dep}")
            elif dep.startswith("worth-") and dep not in upstream:
                self.error(where, f"dev-dependency {dep} is not upstream of {name}")
            features = spec.get("features", []) if isinstance(spec, dict) else []
            if "serde_json" in dep:
                self.error(where, "serde_json is banned in the core")
            if name in DETERMINISTIC and ("serde" in dep or any("serde" in f for f in features)):
                self.error(where, f"serde ({dep}) is banned in packages 1-13")
            if dep in ("getrandom", "rand", "rand_core") and dep in prod and not self.has_kms(crate):
                self.error(where, f"{dep} is only allowed beside LocalKmsProvider")
        is_proc = bool(manifest.get("lib", {}).get("proc-macro"))
        if (name == PROC_MACRO) != is_proc:
            self.error(where, "only worth-macros is a proc-macro crate, and it must be one")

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
            each(r"\bunsafe\b|allow\s*\(\s*unsafe_code", "unsafe code is forbidden outside worth-store os_synchronization.rs")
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
        clock = self.impl_ranges(code, "SystemClock")
        kms = self.impl_ranges(code, "LocalKmsProvider")
        inside = lambda ranges: (lambda offset: any(a <= offset <= b for a, b in ranges))
        each(r"\b(?:SystemTime|Instant)\s*::\s*now\b", "OS time is read only inside the SystemClock impl", inside(clock))
        each(r"\b(?:getrandom|thread_rng|OsRng|from_entropy|from_os_rng)\b|\brand\s*::\s*random\b",
             "OS randomness is read only inside LocalKmsProvider", inside(kms))
        if name in DETERMINISTIC:
            each(r"\b(?:HashMap|HashSet|hash_map|hash_set|hashbrown|RandomState)\b",
                 "hash collections leak iteration order; use BTreeMap/BTreeSet or a sorted Vec")
            each(r"\bserde\b|\b(?:Serialize|Deserialize)\b", "serde is banned in packages 1-13")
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
        workspace = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["members"]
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
        self.check_mirrors()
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
# structs named at each destructuring; rule C keeps capability proofs minted
# by their issuer, at its own clock; rule D bans pointer-address identity,
# which a freed and reallocated object silently inherits.

RELATIONAL_SRC = ROOT / "crates/worth-relational/src"
ROW_CODEC = RELATIONAL_SRC / "rows/codec"
RAW_CELL = re.compile(r"\.cell\(\)\s*(?:\.get\s*\(|\[)")
SEALED_STRUCTS = ("GrantRow", "BranchSharingRow", "DirectoryRow", "FreshAuthProof")
CAPABILITY = re.compile(r"^(?:(?:Result|Option)\s*<\s*)?(?:\w+\s*::\s*)*(\w+(?:Proof|Receipt|Token))\b")
BORROWED_TRAIT = re.compile(r"&\s*(?:'\w+\s+)?(?:mut\s+)?(?:impl|dyn)\b")
CALLER_CLOCK = re.compile(r":.*\b(?:Instant|Timestamp)\b", re.S)
ADDRESS_IDENTITY = re.compile(
    r"\b(?:Arc|Rc)\s*::\s*as_ptr\b|\bptr\s*::\s*(?:addr_eq|from_ref|from_mut)\b"
    r"|\b(?:Arc|Rc|Box)\s*::\s*into_raw\b|\baddr_of(?:_mut)?\s*!"
    r"|&\s*raw\s+(?:const|mut)\b|\bas\s+\*\s*(?:const|mut)\b")
# Existing uses, each pinned to its count: the two worth-expr keys hold the
# keyed `Arc` alive in the same map or list, so no address is reused while
# keyed; worth-ptree prints an address in `Debug` only.
ADDRESS_ALLOWED = {
    "crates/worth-expr/src/evaluation/paths.rs": 1,
    "crates/worth-expr/src/evaluation/compile.rs": 1,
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
    for m in re.finditer(r"\b(" + "|".join(SEALED_STRUCTS) + r")\s*\{", code):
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


if __name__ == "__main__":
    sys.exit(main())
