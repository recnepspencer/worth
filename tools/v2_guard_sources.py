"""Package source checks, shared by every guarded workspace member."""
from __future__ import annotations

import os
import pathlib
import re

from v2_guard_modules import check_module_dag
from v2_guard_rules import (DETERMINISTIC, PROC_MACRO, ROOT, SERVICE_CRATES,
                            check_global_state, check_lint_attributes, check_os_time,
                            check_unit_locks)
from v2_guard_syntax import Fn, angle_end, impl_ranges, line_of, marked, matching, sanitize, split_top
from v2_guard_tree import Findings, per_file, relative

SEAMS = frozenset({
    "Media", "NodeStore", "Index", "Producer", "FactReader", "ReadView",
    "EffectDriver", "KeyProvider", "Clock", "FreshAuthenticator", "HttpAuthenticator"})
DYN_STD = frozenset({"Fn", "FnMut", "FnOnce", "Error", "Display", "Debug", "Write", "Read", "Iterator"})
VERUS_SHIM = "tools/verus/verus_macros.rs"
MAX_PUB_GENERICS = 6
MAX_PUB_ARGS = 6
UNSAFE_EXEMPT_FILE = ("worth-store", "src/media/os_synchronization.rs")
FORBID_FORMS = (
    "#![forbid(unsafe_code)]",
    "#![cfg_attr(not(verus_keep_ghost), forbid(unsafe_code))]",
)
BAD_TEST_NAME = re.compile(
    r"(^|_)(r\d+|round_?\d+|hardening\w*|fix_?\d+|misc|smoke|sanity|basic|works|wip|tmp|todo"
    r"|issue_?\d+|pr_?\d+|ticket_?\d+|bug_?\d+|regression_?\d+)($|_)|^test_|_\d+$")
MIRROR = "proof" + "-mirror:"
# The only production files that may speak JSON: worth-http's wire, codec,
# client-contract and problem-document edges. Every other site uses the
# binary codecs, `worth_id::Derivation` or a typed wrapper from these files
# (`wire::json`, `QueryParams`).
SERDE_JSON_ALLOW = frozenset(f"crates/worth-http/src/{name}.rs" for name in (
    "wire", "codec", "codec/action", "error", "live", "router", "router/dev_feed",
    "router/actions", "router/representation", "router/table",
    "client/openapi", "client/pin", "client/directory"))
# `#[serde(default)]` invents values for absent wire fields; every field is
# explicit. Any exemption is a repository-relative path with its reason.
SERDE_DEFAULT_ALLOW: frozenset[str] = frozenset()
SERDE_DEFAULT = re.compile(r"#\s*\[\s*serde\s*\([^)]*\bdefault\b")


# Only the edge graph issues serial work.
SERIAL_ROOTS = {
    # EdgeGraph promises serial settlement of its transient state machine.
    # It has no Home or request from which to borrow a policy.
    "crates/worth-signal/src/edge/mod.rs": "serial",
}
WORKER_COUNT = re.compile(
    r"\b(?:\w*(?:worker|thread|parallelism|concurrency|helper|pool_size|cpu)\w*|Automatic)\b", re.I)
LITERAL_MIN = re.compile(r"\.\s*min\s*\(\s*\d[\d_]*(?:u(?:size|8|16|32|64))?\s*,?\s*\)")


def check_workers(guard: Findings, rel: str, code: str) -> None:
    """Check sanitized production source, including multiline method chains."""
    if not rel.startswith("crates/"):
        return
    allowed = SERIAL_ROOTS.get(rel)
    body = None
    if allowed and (m := re.search(r"\bfn\s+(?P<name>" + allowed + r")\b", code)):
        body = Fn(code, m).body
    for m in re.finditer(r"\bExecutionRequestPolicy\s*::\s*(?:\{[^}]*?\b)?Serial\b", code):
        if body and body[0] < m.start() < body[1]:
            body = None
            continue
        guard.error(f"{rel}:{line_of(code, m.start())}",
                    "forced ExecutionRequestPolicy::Serial; inherit the request or Home policy")
    # The presets must inherit Home's policy even when a named constant
    # hides the actual worker count.
    if rel in (
        "crates/worth-home/src/config.rs",
        "crates/worth-query-runtime/src/config/mod.rs",
    ):
        for m in re.finditer(r"\bExecutionRequestPolicy\s*::\s*Automatic\b", code):
            guard.error(f"{rel}:{line_of(code, m.start())}", "Home defaults must inherit host parallelism")
    for m in LITERAL_MIN.finditer(code):
        # Consider both the receiver and the binding, e.g. let workers = n.min(8).
        start = max(code.rfind(c, 0, m.start()) for c in ";{}") + 1
        if WORKER_COUNT.search(code, start, m.start()):
            guard.error(f"{rel}:{line_of(code, m.start())}",
                        "literal worker cap; limit workers by policy and available work")


@per_file
def check_source(guard: Findings, name: str, local: str, rel: str, raw: str) -> int:
    """Every rule on one source file, at `local` in its package and `rel` in
    the repository; returns how many public `Error` enums it declares."""
    code = sanitize(raw)

    def each(pattern: str, msg: str, allow=lambda offset: False) -> None:
        for m in re.finditer(pattern, code):
            if not allow(m.start()):
                guard.error(f"{rel}:{line_of(code, m.start())}", msg)

    if name == "worth-home":
        each(r"\b(?:enum|struct|type)\s+\w*Error\b", "worth-home must share the spine Error")
    unsafe_exempt = (name, local) == UNSAFE_EXEMPT_FILE
    if not unsafe_exempt:
        each(r"\bunsafe\b|allow\s*\(\s*unsafe_code", "unsafe code is forbidden outside worth-store media/os_synchronization.rs")
    each(r"\bdyn\s+(?:::)?(?:\w+\s*::\s*)*Any\b", "`dyn Any` is banned")
    each(r"\b(?:std|core)\s*::\s*any\s*::\s*(?:\{[^}]*\bAny\b[^}]*\}|Any\b)", "`Any` erasure is banned")
    if rel not in SERDE_JSON_ALLOW:
        each(r"serde_json", "serde_json is banned outside worth-http's listed JSON edges (SERDE_JSON_ALLOW)")
    each(r"\btoml(?:_edit)?\b", "toml is banned in the core; configuration is typed Rust")
    each(r"\w*_for_test(?:s|ing)?\b", "`*_for_test` items are banned in non-test code")

    def declaration_facade(offset: int) -> bool:
        if rel == "crates/worth/src/lib.rs":
            return bool(re.match(r"pub mod (?:prelude;|(?:platform|testing) \{)", code[offset:]) or (
                code.startswith("pub mod __private {", offset)
                and code[:offset].rstrip().endswith("#[doc(hidden)]")))
        # Opt-in manual naming is a closed export list in each role facade.
        naming = {
            "crates/worth-query-decl/src/lib.rs":
                "worth_macros::{WorthNameDiscriminator,WorthNameRole,WorthNamingScheme}",
            "crates/worth-query-open/src/lib.rs": "worth_query_settle::NamePlan",
        }
        if rel in naming and code.startswith("pub mod advanced_naming", offset):
            expected = "pubmodadvanced_naming{pubuse" + naming[rel] + ";}"
            return "".join(code[offset:].split()).startswith(expected)
        if rel != "crates/worth-query-decl/src/lib.rs":
            return False
        return bool(re.match(r"pub mod lowering;", code[offset:]) or (
            re.match(r"pub mod __macro;", code[offset:])
            and code[:offset].rstrip().endswith("#[doc(hidden)]")))

    each(r"\bpub\s+mod\b", "`pub mod` is banned; re-export a curated surface", declaration_facade)
    each(r"\bpub\s+use\b[^;]*\*", "glob `pub use` is banned")
    if rel == "crates/worth/src/prelude.rs":
        each(r"\b(?:Value|lowering|__\w+)\b", "raw values and macro plumbing are banned in the prelude")
    if rel == "crates/worth-query-decl/src/lib.rs":
        each(r"\bpub\s+use\b[^;]*\b__\w+", "macro plumbing belongs in the hidden __macro module")
    each(r"#\s*\[\s*test\s*\]", "tests live in tests/suite, not src")
    for m in re.finditer(r"\bcfg(?:_attr)?\s*\(", code):
        inner = code[m.end():matching(code, m.end() - 1, "(", ")")]
        if re.search(r"(?<![\w:])test\b", inner):
            guard.error(f"{rel}:{line_of(code, m.start())}", "`cfg(test)` is banned in src")
    kms = impl_ranges(code, "LocalKmsProvider")
    inside = lambda ranges: (lambda offset: any(a <= offset <= b for a, b in ranges))
    check_os_time(guard, rel, code)
    check_workers(guard, rel, code)
    each(r"\b(?:getrandom|thread_rng|OsRng|from_entropy|from_os_rng)\b|\brand\s*::\s*random\b",
         "OS randomness is read only inside LocalKmsProvider", inside(kms))
    each(r"\b(?:HashMap|HashSet|hash_map|hash_set|hashbrown|RandomState)\b",
         "hash collections leak iteration order; use BTreeMap/BTreeSet or a sorted Vec")
    if name in DETERMINISTIC:
        each(r"\bserde\b|\b(?:Serialize|Deserialize)\b", "serde is banned in deterministic packages")
    check_global_state(guard, rel, code)
    if name in SERVICE_CRATES:
        check_unit_locks(guard, rel, code)
    check_lint_attributes(guard, rel, code)
    if name == PROC_MACRO:
        each(r"macro_rules", "worth-macros must not emit or define `macro_rules!`")
    check_macros(guard, rel, code)
    check_traits(guard, rel, raw, code)
    check_structs(guard, rel, raw, code)
    check_fns(guard, rel, code)
    for m in re.finditer(r"\bpub\s+(?:enum|struct)\s+(\w+Error)\b", code):
        guard.error(f"{rel}:{line_of(code, m.start())}", f"`{m.group(1)}`: one public `Error` enum per crate")
    if name == "worth-query-runtime":
        if re.search(r"\bpub\s+enum\s+Error\b", code):
            guard.error(rel, "worth-query-runtime Error must be an opaque pub struct, not a pub enum")
        return len(re.findall(r"\bpub\s+struct\s+Error\b", code))
    return len(re.findall(r"\bpub\s+enum\s+Error\b", code))


def check_macros(guard: Findings, rel: str, code: str) -> None:
    for m in re.finditer(r"\bmacro_rules!\s*(\w+)\s*\{", code):
        body = code[m.end():matching(code, m.end() - 1)]
        if re.search(r"\b" + m.group(1) + r"\s*!", body) and re.search(r":\s*tt\b", body):
            guard.error(f"{rel}:{line_of(code, m.start())}", f"`{m.group(1)}!` is a recursive TT-muncher")


def check_traits(guard: Findings, rel: str, raw: str, code: str) -> None:
    for m in re.finditer(r"\bpub\s+trait\s+(\w+)", code):
        trait = m.group(1)
        if trait in SEAMS or marked(raw, m.start(), "v2-guard: law-trait"):
            continue
        guard.error(f"{rel}:{line_of(code, m.start())}",
                    f"pub trait `{trait}` is neither a sanctioned seam nor marked `v2-guard: law-trait`")
    for m in re.finditer(r"\bdyn\s+((?:\w+\s*::\s*)*)(\w+)", code):
        trait = m.group(2)
        if trait not in SEAMS and trait not in DYN_STD and trait != "Any":
            guard.error(f"{rel}:{line_of(code, m.start())}", f"`dyn {trait}` is not a sanctioned seam")


def check_structs(guard: Findings, rel: str, raw: str, code: str) -> None:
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
                guard.error(f"{rel}:{line_of(code, m.start())}",
                            f"`{m.group(1)}` has pub fields without `// v2-guard: plain-data`")


def check_fns(guard: Findings, rel: str, code: str) -> None:
    for m in re.finditer(r"(?P<vis>pub\s+)?(?:(?:const|async|unsafe)\s+)*fn\s+(?P<name>\w+)", code):
        try:
            fn = Fn(code, m)
        except ValueError:
            continue
        where = f"{rel}:{line_of(code, m.start('name'))}"
        if not m.group("vis"):
            continue
        if any(re.fullmatch(r"(?:mut\s+)?stage\s*:\s*u16", arg.strip()) for arg in fn.args):
            guard.error(where, f"pub fn `{fn.name}` declares a numeric producer stage")
        if len(fn.generics) > MAX_PUB_GENERICS:
            guard.error(where, f"pub fn `{fn.name}` has {len(fn.generics)} generic params (cap {MAX_PUB_GENERICS})")
        if len(fn.args) > MAX_PUB_ARGS:
            guard.error(where, f"pub fn `{fn.name}` has {len(fn.args)} positional args (cap {MAX_PUB_ARGS})")


WORTH_ATTRIBUTE = re.compile(r"#\s*\[\s*worth\s*\(")
PROJECTION = re.compile(r"\b(?:bind_)?(?:stage_)?footprint(?:_versioned)?\s*(?:::\s*<[^()]*>)?\s*\(")
BARE_ALL = re.compile(
    r"(?:return\s+)?(?:Ok\s*\()?\s*(?:\w+\s*::\s*)*Footprint\s*::\s*All"
    r"(?:\s*\.\s*into\s*\(\s*\))?\s*\)?\s*;?\s*")


def unconditional_all(body: str) -> bool:
    """Recognize a direct return or tail expression, including block closures."""
    body = body.strip()
    if body.startswith("{") and body.endswith("}"):
        body = body[1:-1].strip()
    # A branch or early exit can narrow the universal extent to one input.
    if re.search(r"\b(?:if|match|loop|while|for)\b|\?", body):
        return False
    return bool(BARE_ALL.fullmatch(body.rstrip(";").rsplit(";", 1)[-1].strip()))


@per_file
def check_ranked_footprints(guard: Findings, rel: str, raw: str) -> None:
    """Scan declarations and projections, including consumer and court code."""
    if "stage" not in raw and "Footprint" not in raw:
        return
    code = sanitize(raw)
    for attr in WORTH_ATTRIBUTE.finditer(code):
        end = matching(code, attr.end() - 1, "(", ")")
        if any(re.match(r"\s*stage\s*=", arg) for arg in split_top(code[attr.end():end])):
            if rel != "crates/worth-macros/tests/suite/ui/ordered_by_number.rs":
                guard.error(f"{rel}:{line_of(code, attr.start())}", "manual ranked stage is banned")
    if "Footprint" not in code or "All" not in code:
        return

    def check_body(offset: int, body: str) -> None:
        if not unconditional_all(body):
            return
        line = line_of(code, offset)
        previous = raw.splitlines()[line - 2] if line > 1 else ""
        if not re.fullmatch(r"\s*//\s*v2-guard: global-footprint\s+\S.*", previous):
            guard.error(f"{rel}:{line}", "unconditional Footprint::All requires a global-footprint reason")

    named = {"footprint", "stage_footprint", "footprint_versioned"}
    for call in PROJECTION.finditer(code):
        end = matching(code, call.end() - 1, "(", ")")
        args = split_top(code[call.end():end].rstrip().rstrip(","))
        if not args:
            continue
        project = args[-1].strip()
        closure = re.match(r"(?:move\s*)?\|[^|]*\|\s*(?:->[^{}]+)?", project)
        if closure:
            check_body(call.start(), project[closure.end():])
        elif re.fullmatch(r"(?:\w+::)*\w+", project):
            named.add(project.split("::")[-1])
    for m in re.finditer(r"\bfn\s+(?P<name>\w+)\s*(?=\()", code):
        if m.group("name") in named:
            fn = Fn(code, m)
            if fn.body:
                start, end = fn.body
                check_body(m.start(), code[start:end + 1])


@per_file
def check_serde_default(guard: Findings, rel: str, raw: str) -> None:
    """Over every file of a package, tests included: attributes are code, so
    the raw text is read with comments and strings blanked."""
    code = sanitize(raw)
    if rel not in SERDE_DEFAULT_ALLOW:
        for m in SERDE_DEFAULT.finditer(code):
            guard.error(f"{rel}:{line_of(code, m.start())}",
                        "`#[serde(default)]` is banned; every wire field is explicit")


@per_file
def check_test_names(guard: Findings, rel: str, stem: str, raw: str) -> None:
    if stem != "suite" and BAD_TEST_NAME.search(stem):
        guard.error(rel, f"test module `{stem}` is not named for a behaviour")
    code = sanitize(raw)
    for m in re.finditer(r"#\s*\[\s*test\s*\]\s*(?:#\s*\[[^\]]*\]\s*)*fn\s+(\w+)", code):
        test = m.group(1)
        if BAD_TEST_NAME.search(test) or test.count("_") < 2:
            guard.error(f"{rel}:{line_of(code, m.start(1))}", f"test `{test}` is not named for a behaviour")


def written_files(top: pathlib.Path) -> list[pathlib.Path]:
    """Every file under `top`, in path order, outside build output."""
    if not top.exists() or {"target", ".lake"} & set(top.parts):
        return []
    found = []
    for folder, dirs, files in os.walk(top):
        dirs[:] = [d for d in dirs if d not in ("target", ".lake")]
        found += (pathlib.Path(folder, file) for file in files)
    return sorted(found)


@per_file
def check_answer_contracts(guard: Findings, rel: str, raw: str) -> None:
    """Answers carry evidence. User-facing job reads require the viewer."""
    if "answers" not in raw and "JobHost" not in raw:
        return
    code = sanitize(raw)
    for attr in WORTH_ATTRIBUTE.finditer(code):
        end = matching(code, attr.end() - 1, "(", ")")
        if not any(re.match(r"\s*answers\s*=", arg) for arg in split_top(code[attr.end():end])):
            continue
        row = re.match(r"\s*\]\s*(?:#\s*\[[^]]*\]\s*)*(?:pub(?:\s*\([^)]*\))?\s+)?struct\s+\w+\s*\{", code[end + 1:])
        if not row:
            continue
        start = end + row.end()
        for field in re.finditer(r"\b\w+_digest\s*:(?!:)", code[start:matching(code, start)]):
            guard.error(f"{rel}:{line_of(code, start + field.start())}", "stored *_digest field on an answer")
    for start, end in impl_ranges(code, "JobHost"):
        public = re.compile(r"\bpub\s+(?:(?:const|async|unsafe)\s+)*fn\s+(?P<name>\w+)")
        for item in public.finditer(code, start, end):
            fn = Fn(code, item)
            signature = code[item.end():fn.body[0] if fn.body else end]
            # Cancellation authenticates the requester and returns the resulting state.
            if fn.name == "cancel" and any(re.search(r":\s*EntityId\b", arg) for arg in fn.args):
                continue
            if not (re.search(r"(?:^|_)(?:status|watch|issued|refusal)(?:_|$)", fn.name)
                    or re.search(r"\b(?:JobStatus|JobRun|RecordWatch|RefusalOf)\b", signature)):
                continue
            if not any(re.search(r":\s*&\s*(?:'\w+\s+)?(?:\w+\s*::\s*)*Session\s*<", arg) for arg in fn.args):
                guard.error(f"{rel}:{line_of(code, item.start())}", "JobHost status requires a viewer session")


class SourceChecks(Findings):
    # -- sources -------------------------------------------------------------
    def check_member_contracts(self, member: str) -> None:
        for path in self.tree.rust(ROOT / member):
            if "target" not in path.parts:
                check_ranked_footprints(self, self.rel(path), self.tree.read(path))
                check_answer_contracts(self, self.rel(path), self.tree.read(path))

    def check_crate(self, name: str, crate: pathlib.Path) -> None:
        src_files = self.tree.rust(crate / "src")
        self.loc[name] = sum(self.tree.read(p).count("\n") for p in src_files)
        for path in self.tree.rust(crate):
            if "target" in relative(path, crate).split("/"):
                continue
            check_serde_default(self, self.rel(path), self.tree.read(path))
        error_enums = 0
        for path in src_files:
            error_enums += check_source(self, name, relative(path, crate), self.rel(path), self.tree.read(path))
        if name == "worth-home":
            root = sanitize(self.tree.read(crate / "src/lib.rs"))
            exports = re.finditer(r"\bpub\s+use\s+worth_relational\s*::\s*Error\s*;", root)
            if sum(root[:m.start()].count("{") == root[:m.start()].count("}") for m in exports) != 1:
                self.error(self.rel(crate / "src/lib.rs"), "must re-export the spine Error at the crate root")
        elif name in ("worth-query-host", "worth-query-open", "worth-query-ops", "worth"):
            surface = crate / ("src/prelude.rs" if name == "worth" else "src/lib.rs")
            root = sanitize(self.tree.read(surface))
            reexported = bool(re.search(
                r"\bpub\s+use\s+worth_query_(?:runtime|host)\s*::\s*(?:Error\b|\{[^;]*\bError\b)",
                root,
            ))
            if not reexported or error_enums != 0:
                self.error(self.rel(surface),
                           "must re-export the shared opaque Error without declaring a second Error")
        elif name == "worth-query-runtime":
            if error_enums != 1:
                self.error(f"crates/{name}/src", f"{error_enums} public opaque `Error` structs; exactly one is required")
        elif name != PROC_MACRO and error_enums != 1:
            self.error(f"crates/{name}/src", f"{error_enums} public `Error` enums; exactly one is required")
        self.check_lib(name, crate)
        self.check_tests(crate)
        check_module_dag(self, crate)

    def rel(self, path: pathlib.Path) -> str:
        return relative(path, ROOT)

    def check_lib(self, name: str, crate: pathlib.Path) -> None:
        lib = crate / "src/lib.rs"
        rel = self.rel(lib)
        raw = self.tree.read(lib)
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
        if not any(line.strip() for line in block or ()):
            self.error(rel, "lib.rs needs a caller doc-test")

    def check_tests(self, crate: pathlib.Path) -> None:
        tests = crate / "tests"
        if not tests.exists():
            self.error(self.rel(crate), "Tier-1 tests live in tests/suite.rs")
            return
        for path in sorted(tests.iterdir()):
            if self.rel(path) == "crates/worth-query-open/tests/ui" and path.is_dir():
                # Data for suite/native_diagnostics.rs, never a second test target.
                for case in sorted(path.iterdir()):
                    if not case.is_file() or case.suffix not in (".rs", ".stderr"):
                        self.error(self.rel(case), "only paired compiler inputs and stderr snapshots are allowed")
                    elif not all(case.with_suffix(ext).is_file() for ext in (".rs", ".stderr")):
                        self.error(self.rel(case), "missing compiler input or stderr snapshot")
                    elif case.suffix == ".rs" and re.search(r"#\s*\[\s*test\s*\]", sanitize(self.tree.read(case))):
                        self.error(self.rel(case), "Tier-1 tests live in tests/suite.rs")
                    elif case.suffix == ".stderr":
                        text = case.read_text(encoding="utf-8")
                        if (len(text.splitlines()) > 28
                                or len(re.findall(r"^error(?:\[E\d+\])?:", text, re.MULTILINE)) != 1
                                or f"--> {self.rel(case.with_suffix('.rs'))}:" not in text
                                or any(noise in text for noise in ("_, _, _", "__", "JobRun", "Assignment<"))
                                or re.search(r"(?:FieldRef|WritesField|WritableField|GroupField)<(?:[^>]*,)?\s*\d+\s*[,>]", text)):
                            self.error(self.rel(case), "expected one human-readable rustc error in at most 28 lines")
                continue
            if path.name not in ("suite.rs", "suite"):
                self.error(self.rel(path), "only tests/suite.rs and tests/suite/ are allowed")
        suite = tests / "suite.rs"
        if (tests / "suite").is_dir() and not re.search(r"\bmod\s+suite\s*\{", sanitize(self.tree.read(suite))):
            self.error(self.rel(suite), "suite.rs must declare `mod suite { mod ...; }` inline")
        for path in self.tree.rust(tests):
            check_test_names(self, self.rel(path), path.stem, self.tree.read(path))

    def check_verus_shim(self) -> None:
        """The shim lives outside crates/ but compiles into deterministic packages, so it
        keeps their per-file rules."""
        shim = ROOT / VERUS_SHIM
        check_source(self, "worth-value", VERUS_SHIM, VERUS_SHIM, self.tree.read(shim))

    def check_mirrors(self) -> None:
        own = pathlib.Path(__file__).resolve()
        for top in ("crates", "courts", "proofs", "tools"):
            for path in written_files(ROOT / top):
                if path.name == own.name and path.resolve() == own:
                    continue
                try:
                    text = self.tree.read(path)
                except (UnicodeDecodeError, OSError):
                    continue
                if MIRROR in text:
                    self.error(self.rel(path), f"`{MIRROR}` pins are banned; prove inline or check executable vectors")
