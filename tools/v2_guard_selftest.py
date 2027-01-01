#!/usr/bin/env python3
"""Plant one violation per v2_guard rule in a scratch copy and require each to be reported.

Usage: python3 -B tools/v2_guard_selftest.py [--check-anchors | --ownership | --workers | --settlement | --edge | --cycles | --shard INDEX COUNT]

`--check-anchors` only checks, in the checkout and without running the guard,
that every file a case edits exists and still holds the text the case plants at.

Count new reports over the unchanged scratch tree and check that restoring
every edit restores the output. --ownership calls the ownership check
directly. The complete suite runs one --shard process per core; each runs the
guard in process over its own scratch copy (v2_guard_scratch.py), and shard
zero requires the guard CLI to print the same base output.
"""

import pathlib, re, shutil, sys
from v2_guard_scratch import ROOT, Scratch, fan_out

ANCHORS_ONLY = sys.argv[1:] == ['--check-anchors']
OWNERSHIP_ONLY = sys.argv[1:] == ['--ownership']
SCRATCH, S = None, ROOT  # the scratch copy every plant edits, made once the cases are known

def run(*argv):
    if OWNERSHIP_ONLY:
        guard = SCRATCH.guard.Guard()
        SCRATCH.guard.v2_guard_ownership.check(guard, S)
        return '\n'.join([*guard.errors, f'ownership, {len(guard.errors)} errors'])
    return SCRATCH.run(*argv)

def hits(out, expect):
    return sum(expect in line for line in out.splitlines())

P = lambda r: S/r
edge_cases = [
 (f"ban {dep}", f"crates/{crate}/Cargo.toml", "[lints]", f'[build-dependencies]\nalias = {{ package = "{dep}", version = "1" }}\n[lints]', f"{dep} is forbidden")
 for crate, dep in [("worth-id", "tokio"), *(("worth-devtools", d) for d in ("mio", "httparse", "rustls")), ("worth-id","aws-lc-rs"), ("worth-id","rustls"), *((c, d) for c in ("worth-http", "worth-sso", "worth-jobs") for d in ("axum", "tower", "multer", "ring", "hyper", "tokio"))]
] + [("transitive runtime", "Cargo.lock", 'name = "worth-id"\nversion = "0.1.0"\ndependencies = [',
      'name = "worth-id"\nversion = "0.1.0"\ndependencies = [\n "rustls",', "aws-lc-rs is forbidden")]
settlement_cases = [
    (f"settlement {kind}", "crates/worth-query-settle/Cargo.toml", "[lints]",
     f'[{kind}]\nrenamed = {{ package = "worth-merge", version = "1" }}\n[lints]',
     "worth-merge is not an allowed dependency of worth-query-settle")
    for kind in ("dev-dependencies", "target.'cfg(unix)'.build-dependencies")
] + [
    ("settlement optional", "crates/worth-query-settle/Cargo.toml", "[dependencies]",
     '[dependencies]\nalias = { package = "worth-store", version = "1", optional = true }',
     "worth-store is not an allowed dependency of worth-query-settle"),
    ("settlement transitive build", "crates/worth-value/Cargo.toml", "[lints]",
     '[target.\'cfg(unix)\'.build-dependencies]\nalias = { package = "worth-home", version = "1" }\n[lints]',
     "worth-query-settle reaches forbidden dependency worth-home"),
    ("settlement build adapter", [
        ("crates/worth-exec/Cargo.toml", "[lints]",
         '[build-dependencies]\ntool = { package = "adapter", version = "1" }\n[lints]'),
        ("Cargo.lock", "[[package]]",
         '[[package]]\nname = "adapter"\nversion = "1.0.0"\ndependencies = ["worth-query-host"]\n\n[[package]]'),
    ], None, None, "worth-query-settle reaches forbidden dependency worth-query-host"),
    ("settlement spine bypass", "crates/worth-exec/Cargo.toml", "[dependencies]",
     '[dependencies]\nworth-signal.workspace = true',
     "worth-query-settle reaches forbidden dependency worth-signal"),
    ("settlement spine read", "crates/worth-query-settle/src/rules.rs", "\nuse ",
     "\nfn bypass() { rel.view(); }\nuse ", "reads a spine view"),
    ("settlement metadata", "crates/worth-query-settle/src/rules.rs", "\nuse ",
     '\nconst SPACE: &str = "worth.unlisted";\nuse ', "is not listed application-level host metadata"),
]
cases = settlement_cases + edge_cases + [
 ("derive-only storage", "packages/bank-program/src/lib.rs", "use worth::prelude::*;",
  "use worth::__private::__DerivedFieldMarker as Forge;\nuse worth::prelude::*;", "storage admission markers are derive-only"),
 ("binary-only transport", "crates/worth-net/Cargo.toml", "worth-http.workspace = true",
  'worth-http = { workspace = true, features = ["http"] }', 'serde_json is banned in the binary transport'),
 ("dag", 'crates/worth-ptree/Cargo.toml', '[dependencies]\n', '[dependencies]\nworth-expr.workspace = true\n', 'not an allowed dependency'),
 ("exec value", 'crates/worth-exec/Cargo.toml', '[dependencies]\n', '[dependencies]\nworth-value.workspace = true\n', 'not an allowed dependency'),
 ("serde cargo", 'crates/worth-exec/Cargo.toml', '[dependencies]', '[dependencies]\nserde = "1"', 'serde (serde) is banned'),
 ("serde derive", 'crates/worth-exec/src/error.rs', '#[derive(', '#[derive(Deserialize, ', 'serde is banned'),
 ("serde_json", 'crates/worth-id/src/stamp.rs', '\nuse ', '\nuse serde_json::Value;\nuse ', 'serde_json'),
 ("forbid", 'crates/worth-exec/src/lib.rs', '#![forbid(unsafe_code)]', '', 'forbid(unsafe_code)'),
 ("unsafe", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { unsafe {} }\nuse ', 'unsafe code is forbidden'),
 ("two errors", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub enum BudgetError { A }\nuse ', 'one public `Error` enum'),
 ("dyn any", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f(_: &dyn std::any::Any) {}\nuse ', '`dyn Any`'),
 ("for_test", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn reset_for_test() {}\nuse ', '_for_test'),
 ("seam", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub trait Backend { fn go(&self); }\nuse ', 'pub trait `Backend`'),
 ("dyn seam", 'crates/worth-exec/src/budget.rs', '\nuse ', '\ntrait Backend {}\nfn f(_: &dyn Backend) {}\nuse ', '`dyn Backend`'),
 ("mirror", 'proofs/lean/secret_custody/SecretEnvelopeRedaction.lean', '\n', '\n-- proof' + '-mirror: abc\n', 'pins are banned'),
 ("producer order", 'crates/worth-query-open/src/builder.rs', '\nuse ', '\npub fn produce(stage: u16) {}\nuse ', 'numeric producer stage'),
 ("generics", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub fn g<A, B, C, D, E, F, G>() {}\nuse ', '7 generic params'),
 ("args", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub fn h(&self_: u8, a: u8, b: u8, c: (u8, u8), d: u8, e: u8, f: u8) {}\nuse ', '7 positional args'),
 ("pub mod", 'crates/worth-exec/src/lib.rs', 'mod budget;', 'pub mod budget;', '`pub mod`'),
 ("visible macro module", 'crates/worth-query-decl/src/lib.rs', '#[doc(hidden)]\npub mod __macro;', 'pub mod __macro;', '`pub mod`'),
 ("extra manual scheme export", 'crates/worth-query-decl/src/lib.rs', 'pub use worth_macros::{WorthNameDiscriminator', 'pub use worth_macros::{WorthKey, WorthNameDiscriminator', 'pub mod'),
 ("extra manual plan export", 'crates/worth-query-open/src/lib.rs', 'pub use worth_query_settle::NamePlan;', 'pub use worth_query_settle::{NamePlan, RowSet};', 'pub mod'),
 ("other declaration module", 'crates/worth-query-decl/src/lib.rs', 'mod verdict;', 'pub mod verdict;', '`pub mod`'),
 ("macro plumbing on root", 'crates/worth-query-decl/src/lib.rs', 'mod verdict;', 'mod verdict;\npub use decl::__Emission;', 'macro plumbing belongs'),
 ("glob", 'crates/worth-exec/src/lib.rs', 'mod budget;', 'mod budget;\npub use budget::*;', 'glob `pub use`'),
 ("pub field", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub struct Leak { pub x: u8 }\nuse ', 'pub fields without'),
 ("pub tuple field", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub struct Leak(pub u8);\nuse ', 'pub fields without'),
 ("doctest", 'crates/worth-exec/src/lib.rs', lambda text: text.replace('//! ```\n', ''), None, 'needs a caller doc-test'),
 ("blank doctest", 'crates/worth-exec/src/lib.rs', lambda text: re.sub(r'(?s)(//! ```\n).*?(//! ```\n)', r'\1//!\n\2', text, count=1), None,
  'needs a caller doc-test'),
 ("test name", 'crates/worth-exec/tests/suite.rs', '\nmod suite', '\n#[test]\nfn hardening_r4() {}\nmod suite', 'not named for a behaviour'),
 ("cfg test", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n#[cfg(test)]\nmod t {}\nuse ', 'cfg(test)'),
 ("layout", None, {'crates/worth-exec/tests/other.rs': '#[test]\nfn some_behaviour_holds() {}\n'}, None,
  'only tests/suite.rs'),
 ("dyn any path", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nuse std::any;\nfn f(_: &dyn any::Any) {}\nuse ', '`dyn Any`'),
 ("any import", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nuse core::any::Any;\nuse ', '`Any` erasure is banned'),
 ("dyn any outside deterministic packages", "crates/worth-net/src/lib.rs", "#![forbid(unsafe_code)]",
  "#![forbid(unsafe_code)]\nfn f(_: Box<dyn ::std::any::Any + Send>) {}", "`dyn Any` is banned"),
 ("clock", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { let _ = std::time::Instant::now(); }\nuse ', 'OS time'),
 ("rng", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { let _ = rand::thread_rng(); }\nuse ', 'OS randomness'),
 ("hashmap", 'crates/worth-merge/src/plan.rs', '\nuse ', '\nuse std::collections::HashMap;\nuse ', 'hash collections'),
 ("tt muncher", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nmacro_rules! m { () => {}; ($x:tt $($r:tt)*) => { m!($($r)*) }; }\nuse ', 'recursive TT-muncher'),
 ("shim tt muncher", 'tools/verus/verus_macros.rs', '\n#[cfg(', '\nmacro_rules! m { () => {}; ($x:tt $($r:tt)*) => { m!($($r)*) }; }\n#[cfg(', 'recursive TT-muncher'),
 ("shim hashmap", 'tools/verus/verus_macros.rs', '\n#[cfg(', '\nuse std::collections::HashMap;\n#[cfg(', 'hash collections'),
 ("cad role dependency", "courts/cad-graph-court/Cargo.toml", "[dev-dependencies]\n", '[dev-dependencies]\ninternal = { package = "worth-query-decl", version = "0.1" }\n', "application reaches worth-query-decl outside worth"),
 ("userland macro internals", "packages/bank-program/src/lib.rs", "use worth::prelude::*;", "use worth::__private as internals;", "userland names __private"),
 ("userland role dependency", "packages/bank-program/Cargo.toml", "[dependencies]\n", '[build-dependencies]\nhost = { package = "worth-query-host", version = "0.1" }\n[dependencies]\n', "userland package depends on worth-query-host"),
 ("prelude raw values", "crates/worth/src/prelude.rs", "pub use worth_query_host::{", "pub use worth_query_host::{Value,", "raw values and macro plumbing"),
 ("userland firewall", 'packages/bank-program/Cargo.toml', '[dependencies]\n', '[dependencies]\nworth-store.workspace = true\n', 'userland package depends on worth-store'),
 ("userland json", 'packages/bank-program/Cargo.toml', '[dependencies]\n', '[dependencies]\nserde_json = "1"\n', 'serde_json is banned behind the consumer facade'),
 ("userland renamed core", 'packages/bank-program/Cargo.toml', '[dependencies]\n', '[dependencies]\nstore = { package = "worth-store", path = "../../crates/worth-store" }\n', 'userland package depends on worth-store'),
 ("userland renamed json", 'packages/bank-program/Cargo.toml', '[dependencies]\n', '[dependencies]\njson = { package = "serde_json", version = "1" }\n', 'serde_json is banned behind the consumer facade'),
]
# Typed rows, sealed security structs, capability proofs, address identity.
RAW = 'raw positional system-row access'
SEALED = 'hides fields; name every field'
cases += [
 ("raw cell get", 'crates/worth-relational/src/view/posture.rs', '\nuse ',
  '\nfn grant_window(row: &RowVersion) -> bool { matches!(row.cell().get(6), Some(_)) }\nuse ', RAW),
 ("raw cell index", 'crates/worth-home/src/keyed.rs', '\nuse ',
  '\nfn issued(row: &RowVersion) -> &Value { &row.cell()[2] }\nuse ', RAW),
 ("sealed rest pattern", 'crates/worth-relational/src/constraints/authority.rs', '\nuse ',
  '\nfn allows(fields: &[Value]) -> bool { matches!(GrantRow::decode(fields), Ok(GrantRow { allow: true, .. })) }\nuse ', SEALED),
 ("sealed struct update", 'crates/worth-relational/src/constraints/branch_plane.rs', '\nuse ',
  '\nfn open(row: BranchSharingRow) -> BranchSharingRow { BranchSharingRow { forbids_delete: false, ..row } }\nuse ', SEALED),
 ("sealed proof pattern", 'crates/worth-authz/src/reauth/proof.rs', '\nuse ',
  '\nfn nonce_of(proof: &FreshAuthProof) -> u64 { let FreshAuthProof { nonce, .. } = proof; *nonce }\nuse ', SEALED),
 ("proof from trait", 'crates/worth-authz/src/reauth/proof.rs', '\nuse ',
  '\npub fn forge(facts: &impl crate::FactReader) -> Result<FreshAuthProof, Error> { todo!() }\nuse ',
  'from a borrowed trait argument'),
 ("proof at caller clock", 'crates/worth-authz/src/reauth/proof.rs', 'impl FreshAuthProof {',
  'impl FreshAuthProof {\n    pub fn mint(principal: EntityId, at: Timestamp) -> Self { todo!() }',
  'at a caller-supplied instant'),
 ("receipt at caller clock", 'crates/worth-home/src/keyed.rs', '\nuse ',
  '\npub fn issue(run: &KeyedRun, at: Timestamp) -> Option<IssueReceipt> { None }\nuse ',
  'at a caller-supplied instant'),
 ("address memo key", 'crates/worth-relational/src/pages/spill.rs', '\nuse ',
  '\nfn memo_key(value: &Arc<Vec<u8>>) -> usize { Arc::as_ptr(value) as usize }\nuse ',
  'pointer-address identity is banned'),
 ("address from ref", 'crates/worth-relational/src/pages/node.rs', '\nuse ',
  '\nfn leaf_key<T>(node: &T) -> usize { std::ptr::from_ref(node) as usize }\nuse ',
  'pointer-address identity is banned'),
 ("address into raw", 'crates/worth-relational/src/pages/spill.rs', '\nuse ',
  '\nfn leak_key(value: Arc<Vec<u8>>) -> usize { Arc::into_raw(value) as usize }\nuse ',
  'pointer-address identity is banned'),
 ("address of field", 'crates/worth-relational/src/pages/node.rs', '\nuse ',
  '\nfn field_key(node: &(u8, u8)) -> *const u8 { std::ptr::addr_of!(node.0) }\nuse ',
  'pointer-address identity is banned'),
 ("address past pin", 'crates/worth-expr/src/evaluation/compile.rs', '\nuse ',
  '\nfn again(f: &Arc<u8>) -> usize { Arc::as_ptr(f) as usize }\nuse ',
  'pointer-address identity is banned'),
]
# Determinism, OS time and global state, in every package.
GLOBAL = 'global mutable state'
cases += [
 ("hashmap outside deterministic packages", "crates/worth-net/src/lib.rs", "#![forbid(unsafe_code)]",
  "#![forbid(unsafe_code)]\nuse std::collections::HashSet;", "hash collections"),
 ("sleep elsewhere", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nfn nap() { std::thread::sleep(core::time::Duration::from_millis(1)); }\nuse ', '`thread::sleep` waits on OS time'),
 ("sleep imported", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nuse std::thread::{self, sleep};\nfn nap(d: core::time::Duration) { sleep(d) }\nuse ', '`thread::sleep` waits on OS time'),
 ("clock impl elsewhere", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nstruct SystemClock;\nimpl SystemClock { fn now() { let _ = std::time::SystemTime::now(); } }\nuse ', 'OS time is read only'),
 ("clock past pin", 'crates/worth-value/src/clock.rs', 'origin: Instant::now(),',
  'origin: { let _ = Instant::now(); Instant::now() },', "exceed the clock adapter's pin of 3"),
 ("global cache", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nstatic CACHE: OnceLock<Mutex<BTreeMap<u64, u64>>> = OnceLock::new();\nuse ', GLOBAL),
 ("global registry", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\npub(crate) static REG: LazyLock<RwLock<Vec<u8>>> = LazyLock::new(|| RwLock::new(Vec::new()));\nuse ', GLOBAL),
 ("static mut", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nstatic mut HITS: u64 = 0;\nuse ', GLOBAL),
 ("thread local cell", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nthread_local! { static DEPTH: core::cell::Cell<u32> = const { core::cell::Cell::new(0) }; }\nuse ', GLOBAL),
 ("lazy_static", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nlazy_static! { static ref SEEN: Vec<u8> = Vec::new(); }\nuse ', GLOBAL),
]
# `.elapsed()` on a time value reads OS time as surely as `now` does.
OS_TIME = 'OS time is read only'
cases += [
 ("epoch elapsed", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nfn age() { let _ = std::time::UNIX_EPOCH.elapsed(); }\nuse ', OS_TIME),
 ("system epoch elapsed", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nfn age() { let _ = std::time::SystemTime::UNIX_EPOCH.elapsed(); }\nuse ', OS_TIME),
 ("shifted epoch elapsed", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nfn age(d: core::time::Duration) { let _ = (UNIX_EPOCH + d).elapsed(); }\nuse ', OS_TIME),
 ("stored instant elapsed", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nstruct Since { start: std::time::Instant }\nimpl Since {\n    fn age(&self) -> core::time::Duration {\n'
  '        self.start\n            .elapsed()\n    }\n}\nuse ', OS_TIME),
 ("instant elapsed path call", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nfn age(at: &Instant) -> core::time::Duration { Instant::elapsed(at) }\nuse ', OS_TIME),
 ("elapsed past pin", 'crates/worth-value/src/clock.rs', 'let elapsed = self.origin.elapsed().as_nanos();',
  'let elapsed = self.origin.elapsed().as_nanos().max(self.origin.elapsed().as_nanos());',
  "exceed the clock adapter's pin of 3"),
]
# Intra-package module DAG (v2_guard_cycle_cases.py).
from v2_guard_cycle_cases import CYCLE, CYCLE_CASES  # noqa: E402
cases += CYCLE_CASES
# Manifests by real package name; lint configuration that checks itself.
REOPEN = 're-opens a workspace-denied lint'
cases += [
 ("renamed dependency", 'crates/worth-ptree/Cargo.toml', '[dependencies]\n',
  '[dependencies]\nvalue = { package = "worth-expr", path = "../worth-expr" }\n',
  'worth-expr is not an allowed dependency of worth-ptree'),
 ("renamed workspace dependency", [('Cargo.toml', '[workspace.dependencies]\n',
                                    '[workspace.dependencies]\nvalues = { package = "worth-expr", path = "crates/worth-expr" }\n'),
                                   ('crates/worth-ptree/Cargo.toml', '[dependencies]\n', '[dependencies]\nvalues.workspace = true\n')],
  None, None, 'worth-expr is not an allowed dependency of worth-ptree'),
 ("lint removed", 'Cargo.toml', lambda t: re.sub(r'(?m)^print_stderr\s*=.*\n', '', t), None,
  'print_stderr must be "deny" (found missing)'),
 ("lint allowed", 'Cargo.toml', lambda t: re.sub(r'(?m)^unwrap_used\s*=.*$', 'unwrap_used = "allow"', t), None,
  'unwrap_used must be "deny" (found "allow")'),
 ("package lints missing", 'crates/worth-id/Cargo.toml', '[lints]\nworkspace = true\n', '',
  'crates/worth-id/Cargo.toml: `[lints] workspace = true` is required'),
 ("allow denied lint", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\n#[allow(clippy::indexing_slicing)]\nfn at(v: &[u8]) -> u8 { v[0] }\nuse ', REOPEN),
 ("expect lint group", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\n#[expect(clippy::restriction, reason = "x")]\nfn at(v: &[u8]) -> u8 { v[0] }\nuse ', REOPEN),
 ("warn lint multiline", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\n#[cfg_attr(\n    verus_keep_ghost,\n    allow(clippy::ptr_arg, clippy::unwrap_used)\n)]\nfn at() {}\nuse ', REOPEN),
]
# Sealed lifecycle specs, matched by name suffix.
NO_DEFAULT = 'must not implement `Default`'
SPEC_FILE = 'crates/worth-relational/src/constraints/authority.rs'
cases += [
 ("stage spec rest pattern", SPEC_FILE, '\nuse ',
  '\nstruct HomeStageSpec { home: u8, scope: u8 }\nfn home(s: &HomeStageSpec) -> u8 { let HomeStageSpec { home, .. } = s; *home }\nuse ', SEALED),
 ("gate spec struct update", SPEC_FILE, '\nuse ',
  '\nstruct MergeGateSpec { quorum: u8, veto: bool }\nfn relax(base: MergeGateSpec) -> MergeGateSpec { MergeGateSpec { veto: false, ..base } }\nuse ', SEALED),
 ("gate spec default update", SPEC_FILE, '\nuse ',
  '\nstruct MergeGateSpec { quorum: u8, veto: bool }\nfn quorum() -> MergeGateSpec { MergeGateSpec {\n    quorum: 2,\n    ..Default::default()\n} }\nuse ', SEALED),
 ("stage spec derive default", SPEC_FILE, '\nuse ',
  '\n/// A commit stage.\n#[derive(Clone, Default)]\n#[non_exhaustive]\npub(crate) struct CommitStageSpec { fence: u8 }\nuse ', NO_DEFAULT),
 ("stage spec impl default", SPEC_FILE, '\nuse ',
  '\nstruct EntityStageSpec { fence: u8 }\nimpl Default for EntityStageSpec { fn default() -> Self { Self { fence: 0 } } }\nuse ', NO_DEFAULT),
 ("address past ptree pin", 'crates/worth-ptree/src/store.rs', '\nuse std::fmt;',
  '\nuse std::fmt;\nfn again(f: &Arc<u8>) -> usize { Arc::as_ptr(f) as usize }', 'pointer-address identity is banned'),
]
# Legitimate code beside each new rule: none may add a report.
controls = [
 ("atomic id counter and Arc<OnceLock> field", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nstatic NEXT_ID: AtomicU64 = AtomicU64::new(1);\nstatic TABLE: LazyLock<[u32; 4]> = LazyLock::new(|| [0; 4]);\n'
  'fn f(x: &\'static str) -> &\'static str { x }\nstruct Memo { slot: Arc<OnceLock<u64>>, cell: RefCell<u8> }\nuse ', GLOBAL),
 ("verus no-op as_conversions allow", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\n#![cfg_attr(verus_keep_ghost, allow(clippy::as_conversions))]\n#[allow(clippy::ptr_arg)]\nfn n(v: &Vec<u8>) {}\nuse ', REOPEN),
 ("super within one module", [('crates/worth-store/src/wal/frame.rs', '\nuse crate::Error;', '\nuse crate::Error;\nuse crate::blob::BlobId;'),
                              ('crates/worth-store/src/blob/gc.rs', '\nuse std::collections::BTreeSet;',
                               '\nuse std::collections::BTreeSet;\nuse super::wal::Frame;\nuse crate::Error as E;\nfn e() { crate::Error::x(); }')],
  None, None, CYCLE),
 ("crate::Error from every module", [(f'crates/worth-id/src/{m}.rs', '\n', '\nuse crate::Error;\n')
                                     for m in ('band', 'collections', 'entity', 'error_spec', 'linear', 'names',
                                               'stamp', 'width')],
  None, None, CYCLE),
 ("unrelated elapsed method", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nstruct Ticks(u64);\nimpl Ticks { fn elapsed(&self) -> u64 { self.0 } }\n'
  'fn spent(t: &Ticks, at: &[Ticks], b: &ExecutionBudget) -> u64 { t.elapsed() + at[0].elapsed() + b.elapsed() }\n'
  'fn since(started: Ticks) -> u64 { started\n    .elapsed() }\nuse ', OS_TIME),
 ("stage spec named in full", SPEC_FILE, '\nuse ',
  '\n#[derive(Clone, Debug, PartialEq)]\npub(crate) struct HomeStageSpec { home: u8 }\nimpl HomeStageSpec { fn new() -> Self { HomeStageSpec { home: 1 } } }\n'
  'impl From<u8> for HomeStageSpec { fn from(home: u8) -> HomeStageSpec { let HomeStageSpec { home } = Self { home }; HomeStageSpec { home } } }\nuse ', SEALED),
 ("stage spec without default", SPEC_FILE, '\nuse ',
  '\n#[derive(Clone, Debug)]\nstruct CommitStageSpec { fence: u8 }\nimpl Default for Other { fn default() -> Self { todo!() } }\nuse ', NO_DEFAULT),
]

cases += [
 ("missing shared error", 'crates/worth-home/src/lib.rs', 'pub use worth_relational::Error;',
  'use worth_relational::Error;', 'must re-export the spine Error'),
 ("second home error", 'crates/worth-home/src/lib.rs', 'pub use worth_relational::Error;',
  'pub use worth_relational::Error; enum PrivateError {}', 'must share the spine Error'),
 ("dead home export", 'crates/worth-home/src/lib.rs', 'pub use worth_relational::Error;',
  'pub use worth_relational::Error; pub use live::UnusedLive;', 'never names it'),
 ("dead export", 'crates/worth-relational/src/lib.rs', 'pub use worth_ptree::Aabb;',
  'pub use worth_ptree::Aabb;\npub use rows::UnusedRow;', 'never names it'),
 ("stale export allowance", 'crates/worth-query-host/src/history/lines.rs', '\nuse ',
  '\nfn noted(_: &worth_home::CommitNote<\'_>) {}\nuse ', 'now names'),
]

from v2_guard_host_cases import HOST_CASES, HOST_CONTROLS  # noqa: E402
from v2_guard_ownership_cases import OWNERSHIP_CASES, OWNERSHIP_CONTROLS  # noqa: E402
from v2_guard_codec_cases import CODEC_CASES, CODEC_CONTROLS  # noqa: E402
from v2_guard_worker_cases import WORKER_CASES, WORKER_CONTROLS  # noqa: E402
def ranked_case(name, code, diagnostic):
    return (name, "crates/worth-exec/src/budget.rs", "\nuse ", f"\n{code}\nuse ", diagnostic)


MANUAL_STAGE = "manual ranked stage is banned"
GLOBAL_FOOTPRINT = "unconditional Footprint::All"
cases += [
    ranked_case("manual stage", "#[worth(reads(A), stage = 7)] struct P;", MANUAL_STAGE),
    ranked_case("global root", "b.footprint(R, |_| Footprint::All);", GLOBAL_FOOTPRINT),
    ranked_case("named global", "fn project(r: u64) -> Footprint { let _ = r; Footprint::All }\nb.footprint(R, project);", GLOBAL_FOOTPRINT),
    ranked_case("global stage", "b.stage_footprint::<P>(1, move |_| { Footprint::All.into() });", GLOBAL_FOOTPRINT),
    ranked_case("empty exemption", "// v2-guard: global-footprint  \nb.footprint_versioned(R, 2, |_| Ok(Footprint::All.into()));", GLOBAL_FOOTPRINT),
]
controls += [
    ranked_case("nested stage field", "#[worth(one_of(stage = [Open, Closed]))] struct R;", MANUAL_STAGE),
    ranked_case("inferred stage", '#[worth(after(P), footprint = Q)] struct R; let stage = 1;', MANUAL_STAGE),
    ranked_case("conditional global", "b.footprint(R, |r| if r { Footprint::All } else { keys(r) });", GLOBAL_FOOTPRINT),
    ranked_case("justified global", "// v2-guard: global-footprint checks full coverage\nb.footprint(R, |_| Footprint::All);", GLOBAL_FOOTPRINT),
]

cases += HOST_CASES + OWNERSHIP_CASES + CODEC_CASES + WORKER_CASES
controls += HOST_CONTROLS + OWNERSHIP_CONTROLS + CODEC_CONTROLS + WORKER_CONTROLS

def edited(rel, old, new):
    """(text, text with one edit applied); a missing file or anchor raises."""
    text = P(rel).read_text()
    changed = old(text) if callable(old) else text.replace(old, new, 1)
    assert changed != text, (rel, 'anchor missing: the mutant changed nothing', old)
    return text, changed

def edit(rel, old, new):
    """Apply one edit; return the restore action."""
    text, changed = edited(rel, old, new)
    P(rel).write_text(changed)
    return lambda: P(rel).write_text(text)

def plants(rel, old, new):
    """The edits one case makes to existing files: planted files edit only the workspace members."""
    if rel is None:
        return [('Cargo.toml', 'members = [', '')] if new else []
    return rel if isinstance(rel, list) else [(rel, old, new)]

if ANCHORS_ONLY:  # every case's anchors, and those of the fixed plants after the case loop
    edits = [e for _, *case, _ in cases + controls for e in plants(*case)] + [
        (rel, old, '\0') for rel, old in [('Cargo.toml', '\nindexing_slicing = '), ('crates/worth-exec/Cargo.toml', '[dependencies]\n'),
                                         ('crates/worth-relational/src/rows/codec/grant.rs', '\nuse '), ('crates/worth-id/Cargo.toml', '[lints]')]]
    missing = []
    for e in edits:
        try: edited(*e)
        except (AssertionError, OSError) as err: missing.append(f'{e[0]}: {err.args[-1]!r}')
    # The blast-radius plant needs a new edge.
    if 'worth-id' in P('crates/worth-exec/Cargo.toml').read_text():
        missing.append('worth-exec already depends on worth-id')
    missing += [f'{path}: a planted path already exists' for _, rel, old, new, _ in cases + controls
                if rel is None for path in [*old, *([new] if new else [])] if P(path).exists()]
    print('\n'.join(f'ANCHOR MISSING {m}' for m in missing) or f'{len(edits)} selftest anchors present')
    sys.exit(1 if missing else 0)

FIXED_PLANTS = 5  # size reporting, lint warn, codec owns raw cells, blast radius, blast radius cycle
if not sys.argv[1:]:
    sys.exit(fan_out(__file__, len(cases) + len(controls) + FIXED_PLANTS))
fails = shard = 0
if sys.argv[1:2] == ['--shard']:
    shard, count = map(int, sys.argv[2:])
    assert 0 <= shard < count <= len(cases)
    cases, controls = cases[count - 1 - shard::count], controls[count - 1 - shard::count]  # shard zero, with the fixed plants, gets fewest
elif OWNERSHIP_ONLY:
    cases, controls, shard = OWNERSHIP_CASES, OWNERSHIP_CONTROLS, 1
elif sys.argv[1:] == ['--workers']:
    cases, controls, shard = WORKER_CASES, WORKER_CONTROLS, 1
elif sys.argv[1:] == ['--settlement']:
    cases, controls, shard = settlement_cases, [], 1
elif sys.argv[1:] == ['--edge']:
    cases = edge_cases
elif sys.argv[1:] == ['--cycles']:
    cases = CYCLE_CASES
SCRATCH = Scratch(); S = SCRATCH.root; base = run()
print('base:', base.strip().splitlines()[-1])
if not base.strip().endswith(', 0 errors'):
    sys.exit('guard failed before planting violations:\n' + base)
assert shard or SCRATCH.cli().stdout == base, 'the guard CLI must print what the in-process guard prints'

def mutate(rel, old, new):
    """Run the guard on the tree with one case applied, then restore it."""
    if rel is None:  # files planted beside the tree, and optionally a new workspace member
        manifest = P('Cargo.toml').read_text()
        if new:
            P('Cargo.toml').write_text(manifest.replace('members = [', f'members = [\n    "{new}",', 1))
        for planted, content in old.items():
            P(planted).parent.mkdir(parents=True, exist_ok=True)
            P(planted).write_text(content)
        out = run()
        for planted in old:
            P(planted).unlink()
        if new:
            shutil.rmtree(P(new))
        P('Cargo.toml').write_text(manifest)
        return out
    restores = [edit(*e) for e in plants(rel, old, new)]
    out = run()
    for restore in reversed(restores):
        restore()
    return out

for label, rel, old, new, expect in cases:
    out = mutate(rel, old, new)
    hit = hits(out, expect) > hits(base, expect)
    fails += not hit
    print(('KILLED ' if hit else 'SURVIVED ') + label + ('' if hit else '\n' + out[-600:]))
if cases is edge_cases or cases is CYCLE_CASES:
    sys.exit(1 if fails else 0)
for label, rel, old, new, absent in controls:
    out = mutate(rel, old, new)
    held = hits(out, absent) == hits(base, absent)
    fails += not held
    print(('HELD ' if held else 'FLAGGED ') + label + ('' if held else '\n' + out[-600:]))

if shard:  # The fixed plants below run once on shard zero.
    assert run() == base
    sys.exit(1 if fails else 0)

# Each file crosses the old file limit. Together they exceed worth-id's
# former 6,500 lines even if the rest of that package shrinks to nothing.
large = {f'crates/worth-id/src/size_{i}.rs': 'const _: () = ();\n' * 401 for i in range(17)}
added = sum(text.count('\n') for text in large.values())
expected = re.sub(r'(\d+) prod LOC', lambda m: f'{int(m[1]) + added} prod LOC', base)
sized = mutate(None, large, None)
reported = sized == expected and sized != base
fails += not reported
print(('HELD ' if reported else 'FLAGGED ') + 'file and package sizes are informational'
      + ('' if reported else '\n' + sized[-600:]))

# A lint downgraded from "deny" to "warn" is reported. Judged against the same
# table with every lint at "deny", so the levels the tree has today don't matter.
LINTS = ('as_conversions', 'unwrap_used', 'expect_used', 'panic', 'todo', 'unimplemented', 'indexing_slicing',
         'wildcard_enum_match_arm', 'let_underscore_must_use', 'result_unit_err', 'dbg_macro', 'print_stdout',
         'print_stderr')
WARNED = 'indexing_slicing must be "deny" (found "warn")'
root_manifest = P('Cargo.toml'); root_text = root_manifest.read_text()
all_denied = re.sub(r'(?m)^(' + '|'.join(LINTS) + r')\s*=.*$', r'\1 = "deny"', root_text)
root_manifest.write_text(all_denied); denied = run()
root_manifest.write_text(all_denied.replace('\nindexing_slicing = "deny"\n', '\nindexing_slicing = "warn"\n', 1)); warned = run()
root_manifest.write_text(root_text)
warn_hit = hits(warned, WARNED) == 1 and hits(denied, WARNED) == 0 and hits(denied, 'must be "deny"') == 0
fails += not warn_hit
print(('KILLED ' if warn_hit else 'SURVIVED ') + 'lint warn' + ('' if warn_hit else '\n' + warned[-600:]))
assert run() == base, 'restoring every mutant must give back the base output'

# The codec module owns positional layouts, so raw access there is no error.
codec = P('crates/worth-relational/src/rows/codec/grant.rs'); codec_text = codec.read_text()
codec.write_text(codec_text.replace('\nuse ', '\nfn third(row: &RowVersion) -> Option<&Value> { row.cell().get(3) }\nuse ', 1))
codec_out = run(); codec.write_text(codec_text)
codec_clean = hits(codec_out, RAW) == hits(base, RAW)
fails += not codec_clean
print(('KILLED ' if codec_clean else 'SURVIVED ') + 'codec owns raw cells' + ('' if codec_clean else '\n' + codec_out[-600:]))

# Only worth-exec adds to worth-id's blast. Its dependents already reach worth-id.
def radius_rows(out):
    rows = {}
    for line in out.splitlines():
        cells = [c.strip().replace(',', '') for c in line.split('|')[1:-1]]
        if len(cells) == 4 and cells[0].startswith('worth-'):
            rows[cells[0]] = tuple(int(c) for c in cells[1:])
    return rows
before = radius_rows(run('--blast-radius'))
exec_manifest = P('crates/worth-exec/Cargo.toml'); text = exec_manifest.read_text()
assert '[dependencies]' in text and 'worth-id' not in text, 'blast-radius plant must add a new edge'
exec_manifest.write_text(text.replace('[dependencies]\n', '[dependencies]\nworth-id.workspace = true\n', 1))
radius = run('--blast-radius')
exec_manifest.write_text(text)
after = radius_rows(radius)
id_before, id_after, exec_loc = before['worth-id'], after['worth-id'], before['worth-exec'][0]
blast_hit = (id_after[1] == id_before[1] + 1 and id_after[2] == id_before[2] + exec_loc
             and 'critical path (LOC):' in radius)
fails += not blast_hit
print(('KILLED ' if blast_hit else 'SURVIVED ') + 'blast radius' + ('' if blast_hit else '\n' + radius[-600:]))
# A cyclic manifest is reported, not a recursion crash.
id_manifest = P('crates/worth-id/Cargo.toml'); id_text = id_manifest.read_text()
exec_manifest.write_text(text.replace('[dependencies]\n', '[dependencies]\nworth-id.workspace = true\n', 1))
id_manifest.write_text(id_text.replace('[lints]', '[dependencies]\nworth-exec.workspace = true\n\n[lints]', 1) if '[dependencies]' not in id_text
                       else id_text.replace('[dependencies]\n', '[dependencies]\nworth-exec.workspace = true\n', 1))
cyclic = SCRATCH.cli('--blast-radius')  # a crash shows only in a real process
exec_manifest.write_text(text); id_manifest.write_text(id_text)
cycle_hit = 'dependency cycle through' in cyclic.stdout and 'Traceback' not in cyclic.stderr and cyclic.returncode == 1
fails += not cycle_hit
print(('KILLED ' if cycle_hit else 'SURVIVED ') + 'blast radius cycle' + ('' if cycle_hit else '\n' + (cyclic.stdout + cyclic.stderr)[-600:]))
print('survivors:', fails); sys.exit(1 if fails else 0)
