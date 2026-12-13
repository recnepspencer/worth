"""Package source checks, shared by every guarded workspace member."""
from __future__ import annotations

import pathlib
import re

from v2_guard_modules import check_module_dag
from v2_guard_rules import (CORE, DETERMINISTIC, PROC_MACRO, ROOT, check_global_state,
                            check_lint_attributes, check_os_time)
from v2_guard_syntax import Fn, angle_end, line_of, marked, matching, sanitize, split_top

SEAMS = frozenset({
    "Media", "NodeStore", "Index", "Producer", "FactReader", "ReadView",
    "EffectDriver", "KeyProvider", "Clock", "FreshAuthenticator", "HttpAuthenticator"})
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


class SourceChecks:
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
        if name == "worth-home":
            root = sanitize((crate / "src/lib.rs").read_text())
            exports = re.finditer(r"\bpub\s+use\s+worth_relational\s*::\s*Error\s*;", root)
            if sum(root[:m.start()].count("{") == root[:m.start()].count("}") for m in exports) != 1:
                self.error(self.rel(crate / "src/lib.rs"), "must re-export the spine Error at the crate root")
        elif name != PROC_MACRO and error_enums != 1:
            self.error(f"crates/{name}/src", f"{error_enums} public `Error` enums; exactly one is required")
        self.check_lib(name, crate)
        self.check_tests(crate)
        check_module_dag(self, crate)

    def rel(self, path: pathlib.Path) -> str:
        return path.relative_to(ROOT).as_posix()

    def check_source(self, name: str, crate: pathlib.Path, path: pathlib.Path) -> int:
        raw = path.read_text()
        code = sanitize(raw)
        rel = self.rel(path)

        def each(pattern: str, msg: str, allow=lambda offset: False) -> None:
            for m in re.finditer(pattern, code):
                if not allow(m.start()):
                    self.error(f"{rel}:{line_of(code, m.start())}", msg)

        if name == "worth-home":
            each(r"\b(?:enum|struct|type)\s+\w*Error\b", "worth-home must share the spine Error")
        local = path.relative_to(crate).as_posix()
        unsafe_exempt = (name, local) == UNSAFE_EXEMPT_FILE
        if not unsafe_exempt:
            each(r"\bunsafe\b|allow\s*\(\s*unsafe_code", "unsafe code is forbidden outside worth-store media/os_synchronization.rs")
        each(r"\bdyn\s+(?:::)?(?:\w+\s*::\s*)*Any\b", "`dyn Any` is banned")
        each(r"\b(?:std|core)\s*::\s*any\s*::\s*(?:\{[^}]*\bAny\b[^}]*\}|Any\b)", "`Any` erasure is banned")
        if name != "worth-http":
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
            each(r"\bserde\b|\b(?:Serialize|Deserialize)\b", "serde is banned in deterministic packages")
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
        """The shim lives outside crates/ but compiles into deterministic packages, so it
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
