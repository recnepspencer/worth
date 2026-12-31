"""Shared package rules, determinism and lint enforcement."""
from __future__ import annotations

import pathlib
import re
import tomllib

from v2_guard_syntax import impl_ranges, line_of, matching, sanitize


ROOT = pathlib.Path(__file__).resolve().parents[1]

# Ordered: the position is the package number. Packages 1-16 carry the
# determinism and no-serde rules. worth-signal-wasm is deferred, not core.
CORE: dict[str, frozenset[str]] = {
    "worth-id": frozenset(),
    "worth-value": frozenset({"worth-id"}),
    "worth-expr": frozenset({"worth-id", "worth-value"}),
    "worth-ptree": frozenset({"worth-id", "worth-value"}),
    "worth-exec": frozenset(),
    "worth-merge": frozenset({"worth-id"}),
    "worth-signal": frozenset({"worth-id", "worth-ptree", "worth-exec"}),
    "worth-store": frozenset({"worth-id"}),
    "worth-authz": frozenset({"worth-id", "worth-value", "worth-ptree"}),
    "worth-schema": frozenset({
        "worth-id", "worth-value", "worth-ptree", "worth-authz"}),
    "worth-relational": frozenset({
        "worth-id", "worth-value", "worth-ptree", "worth-exec",
        "worth-merge", "worth-signal", "worth-store", "worth-authz", "worth-schema"}),
    "worth-home": frozenset({
        "worth-id", "worth-value", "worth-ptree", "worth-exec", "worth-merge",
        "worth-signal", "worth-store", "worth-authz", "worth-relational"}),
    # worth-id derives entity table ids once, at expansion time.
    "worth-macros": frozenset({"worth-id"}),
    "worth-query-decl": frozenset({
        "worth-id", "worth-value", "worth-expr", "worth-authz", "worth-macros"}),
    "worth-query-settle": frozenset({
        "worth-id", "worth-value", "worth-exec", "worth-authz", "worth-relational", "worth-query-decl"}),
    "worth-query-runtime": frozenset({
        "worth-query-settle",
        "worth-id", "worth-value", "worth-query-decl", "worth-relational", "worth-home", "worth-signal",
        "worth-store", "worth-exec", "worth-authz", "worth-merge"}),
    "worth-query-host": frozenset({
        "worth-query-runtime", "worth-query-settle",
        "worth-id", "worth-value", "worth-query-decl", "worth-relational", "worth-home", "worth-signal",
        "worth-store", "worth-exec", "worth-authz", "worth-merge"}),
    "worth-query-open": frozenset({
        "worth-query-runtime", "worth-query-host", "worth-query-settle",
        "worth-id", "worth-value", "worth-query-decl", "worth-relational", "worth-home",
        "worth-store", "worth-exec", "worth-authz"}),
    "worth-query-ops": frozenset({
        "worth-query-runtime", "worth-query-host", "worth-query-settle",
        "worth-id", "worth-value", "worth-query-decl", "worth-relational", "worth-home", "worth-signal",
        "worth-store", "worth-exec", "worth-authz", "worth-merge"}),
    "worth-http": frozenset({
        "worth-id", "worth-signal", "worth-query-decl", "worth-query-host"}),
    "worth-net": frozenset({
        "worth-query-decl", "worth-http", "worth-query-host", "worth-query-ops"}),
    "worth-devtools": frozenset({
        "worth-signal", "worth-store", "worth-query-decl", "worth-query-host",
        "worth-query-open", "worth-query-ops"}),
    "worth-sso": frozenset({
        "worth-id", "worth-value", "worth-signal", "worth-query-decl", "worth-query-host",
        "worth-query-open", "worth-query-ops", "worth-http", "worth-net"}),
    "worth-jobs": frozenset({
        "worth-id", "worth-value", "worth-query-decl", "worth-query-host",
        "worth-query-open", "worth-query-ops", "worth-http", "worth-sso"}),
}
DETERMINISTIC = frozenset(CORE) - {"worth-http", "worth-net", "worth-devtools", "worth-sso", "worth-jobs"}
# Userland packages in packages/ sit above the facade, outside the core,
# and may import only the consumer facades: the firewall that proves an
# application builds on worth-query-decl + worth-query-host and the public
# edge facades (HTTP, PQ-mTLS, identity, jobs, devtools) alone.
USERLAND_FACADE = frozenset({
    "worth-query-decl", "worth-query-host", "worth-query-open", "worth-query-ops",
    "worth-http", "worth-net", "worth-sso", "worth-jobs", "worth-devtools"})
PROC_MACRO = "worth-macros"
# Court trees that stand in for userland: CAD's end-to-end journeys name only
# the consumer facades (no core package, no JSON), and of their court's own
# library only its instruments, which reach no WORTH API.
USERLAND_COURTS = {
    "courts/cad-graph-court/tests/suite/large_geometry_spillover":
        ("cad_graph_court", frozenset({"allocations_during", "Allocated"})),
}
USERLAND_CRATES = frozenset({
    "worth_query_decl", "worth_query_host", "worth_query_open", "worth_query_ops"})
CRATE_PATH = re.compile(r"\b(?:use|extern\s+crate)\s+(?:::\s*)?(\w+)\b|\b(worth_\w+|serde_json)\s*::")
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
# Service crates and userland packages hold no ad-hoc unit lock. A
# `Mutex<()>` orders callers around state the home already orders: decide in
# one home transaction (`act`, `govern`) and let a lost race rerun it.
SERVICE_CRATES = frozenset({"worth-sso", "worth-jobs"})
UNIT_LOCK = re.compile(
    r"\b(?:Mutex|RwLock)\s*(?:::\s*)?(?:<\s*\(\s*\)\s*>|::\s*new\s*\(\s*\(\s*\)\s*\))")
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
    clock = impl_ranges(code, "SystemClock")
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


def check_unit_locks(guard: Guard, rel: str, code: str) -> None:
    for m in UNIT_LOCK.finditer(code):
        guard.error(f"{rel}:{line_of(code, m.start())}",
                    f"`{m.group()}` is an ad-hoc unit lock in a service package; decide inside one home "
                    "transaction (`act` or `govern`) and let a lost race rerun it")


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


def check_userland_courts(guard: Guard) -> None:
    """A userland court tree names only the consumer facades and its court's instruments.

    A crate is named however it is spelled: by path, in a `use` group, under
    an alias or bare. Its court is named only by a path to its instruments,
    never aliased or globbed.
    """
    members = tomllib.loads(guard.tree.read(ROOT / "Cargo.toml"))["workspace"]["members"]
    crates = {pathlib.Path(member).name.replace("-", "_") for member in members} | {"serde_json"}
    for tree, (court, instruments) in USERLAND_COURTS.items():
        root = ROOT / tree
        if not root.with_suffix(".rs").exists():
            guard.error(tree, "userland court tree is missing")
            continue
        named = re.compile(r"\b(?:" + "|".join(sorted(crates - USERLAND_CRATES - {court})) + r")\b")
        for path in [root.with_suffix(".rs"), *guard.tree.rust(root)]:
            code, rel = sanitize(guard.tree.read(path)), guard.rel(path)
            found_at = {}
            for found in CRATE_PATH.finditer(code):
                crate = found.group(1) or found.group(2)
                if (crate.startswith("worth_") or crate == "serde_json") and crate not in USERLAND_CRATES:
                    found_at.setdefault((line_of(code, found.start()), crate), None)
            for found in named.finditer(code):
                found_at.setdefault((line_of(code, found.start()), found.group()), None)
            for line, crate in sorted(found_at):
                guard.error(f"{rel}:{line}", f"userland court names {crate}; import only {sorted(USERLAND_CRATES)}")
            for found in re.finditer(rf"\b{court}\b(\s*::\s*(\{{[^}}]*\}}|\w+))?", code):
                where = f"{rel}:{line_of(code, found.start())}"
                if found.group(1) is None:
                    guard.error(where, f"userland court names {court} other than by a path to its instruments {sorted(instruments)}")
                    continue
                for name in set(re.findall(r"\w+", found.group(2))) - instruments:
                    guard.error(where, f"userland court names {court}::{name}; only its instruments {sorted(instruments)}")
