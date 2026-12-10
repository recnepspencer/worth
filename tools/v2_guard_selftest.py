#!/usr/bin/env python3
"""Plant one violation per v2_guard rule in a scratch copy and require each to be reported.

Usage: python3 tools/v2_guard_selftest.py

The guard runs once on the unchanged scratch copy first: the base output. The
tree need not be clean, since other work may be in flight. A mutant is KILLED
when its output has more lines carrying the expected message than the base
output has, so a message the tree already earns cannot pass for a kill, and a
line shift in a file with an existing error is not a new report. A control is
held when that count does not grow. After every mutant is restored the output
must equal the base output exactly; on a clean tree that is `0 errors`, which
the full gate requires.
"""

import pathlib, re, shutil, subprocess, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
SCRATCH = tempfile.TemporaryDirectory(prefix="v2-guard-")
S = pathlib.Path(SCRATCH.name)
for part in ("crates", "packages", "tools", "proofs"):
    shutil.copytree(ROOT / part, S / part, ignore=shutil.ignore_patterns("target", ".lake"))
shutil.copy(ROOT / "Cargo.toml", S / "Cargo.toml")


NET_MANIFEST = '[package]\nname = "worth-net"\nversion = "0.1.0"\nedition = "2024"\n'


def run():
    return subprocess.run([sys.executable, str(S/'tools/v2_guard.py')], capture_output=True, text=True).stdout


def hits(out, expect):
    return sum(expect in line for line in out.splitlines())


base = run()
print('base:', base.strip().splitlines()[-1])
P = lambda r: S/r
cases = [
 ("dag", 'crates/worth-ptree/Cargo.toml', '[dependencies]\n', '[dependencies]\nworth-value.workspace = true\n', 'not an allowed dependency'),
 ("exec value", 'crates/worth-exec/Cargo.toml', '[dev-dependencies]\n', '[dependencies]\nworth-value.workspace = true\n\n[dev-dependencies]\n', 'not an allowed dependency'),
 ("serde cargo", 'crates/worth-exec/Cargo.toml', '[dev-dependencies]', '[dependencies]\nserde = "1"\n[dev-dependencies]', 'serde (serde) is banned'),
 ("serde derive", 'crates/worth-exec/src/error.rs', '#[derive(', '#[derive(Deserialize, ', 'serde is banned'),
 ("serde_json", 'crates/worth-id/src/stamp.rs', '\nuse ', '\nuse serde_json::Value;\nuse ', 'serde_json'),
 ("file lines", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n'*400 + 'use ', 'exceeds 400'),
 ("forbid", 'crates/worth-exec/src/lib.rs', '#![forbid(unsafe_code)]', '', 'forbid(unsafe_code)'),
 ("unsafe", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { unsafe {} }\nuse ', 'unsafe code is forbidden'),
 ("two errors", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub enum BudgetError { A }\nuse ', 'one public `Error` enum'),
 ("dyn any", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f(_: &dyn std::any::Any) {}\nuse ', '`dyn Any`'),
 ("for_test", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn reset_for_test() {}\nuse ', '_for_test'),
 ("seam", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub trait Backend { fn go(&self); }\nuse ', 'pub trait `Backend`'),
 ("dyn seam", 'crates/worth-exec/src/budget.rs', '\nuse ', '\ntrait Backend {}\nfn f(_: &dyn Backend) {}\nuse ', '`dyn Backend`'),
 ("mirror", 'proofs/lean/secret_custody/SecretEnvelopeRedaction.lean', '\n', '\n-- proof' + '-mirror: abc\n', 'pins are banned'),
 ("generics", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub fn g<A, B, C, D, E, F, G>() {}\nuse ', '7 generic params'),
 ("args", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub fn h(&self_: u8, a: u8, b: u8, c: (u8, u8), d: u8, e: u8, f: u8) {}\nuse ', '7 positional args'),
 ("pub mod", 'crates/worth-exec/src/lib.rs', 'mod budget;', 'pub mod budget;', '`pub mod`'),
 ("glob", 'crates/worth-exec/src/lib.rs', 'mod budget;', 'mod budget;\npub use budget::*;', 'glob `pub use`'),
 ("pub field", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub struct Leak { pub x: u8 }\nuse ', 'pub fields without'),
 ("pub tuple field", 'crates/worth-exec/src/budget.rs', '\nuse ', '\npub struct Leak(pub u8);\nuse ', 'pub fields without'),
 ("doctest", 'crates/worth-exec/src/lib.rs', '//! ```\n', '//! ```\n' + '//! let _ = 1;\n'*15, 'caller doc-test is'),
 ("test name", 'crates/worth-exec/tests/suite.rs', '\nmod suite', '\n#[test]\nfn hardening_r4() {}\nmod suite', 'not named for a behaviour'),
 ("cfg test", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n#[cfg(test)]\nmod t {}\nuse ', 'cfg(test)'),
 ("layout", None, {'crates/worth-exec/tests/other.rs': '#[test]\nfn some_behaviour_holds() {}\n'}, None,
  'only tests/suite.rs'),
 ("dyn any path", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nuse std::any;\nfn f(_: &dyn any::Any) {}\nuse ', '`dyn Any`'),
 ("any import", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nuse core::any::Any;\nuse ', '`Any` erasure is banned'),
 ("dyn any outside 1-13", None, {'crates/worth-net/Cargo.toml': NET_MANIFEST,
                                 'crates/worth-net/src/lib.rs': 'fn f(_: Box<dyn ::std::any::Any + Send>) {}\n'},
  'crates/worth-net', 'crates/worth-net/src/lib.rs:1: `dyn Any` is banned'),
 ("clock", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { let _ = std::time::Instant::now(); }\nuse ', 'OS time'),
 ("rng", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nfn f() { let _ = rand::thread_rng(); }\nuse ', 'OS randomness'),
 ("hashmap", 'crates/worth-merge/src/plan.rs', '\nuse ', '\nuse std::collections::HashMap;\nuse ', 'hash collections'),
 ("inline always", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n#[inline(always)]\nfn big() {\n' + '    let _ = 1;\n'*16 + '}\nuse ', '#[inline(always)]'),
 ("tt muncher", 'crates/worth-exec/src/budget.rs', '\nuse ', '\nmacro_rules! m { () => {}; ($x:tt $($r:tt)*) => { m!($($r)*) }; }\nuse ', 'recursive TT-muncher'),
 ("shim file lines", 'tools/verus/verus_macros.rs', '\n#[cfg(', '\n'*400 + '#[cfg(', 'lines exceeds 400'),
 ("shim tt muncher", 'tools/verus/verus_macros.rs', '\n#[cfg(', '\nmacro_rules! m { () => {}; ($x:tt $($r:tt)*) => { m!($($r)*) }; }\n#[cfg(', 'recursive TT-muncher'),
 ("shim hashmap", 'tools/verus/verus_macros.rs', '\n#[cfg(', '\nuse std::collections::HashMap;\n#[cfg(', 'hash collections'),
 ("userland firewall", 'packages/worth-review-pkg/Cargo.toml', '[dependencies]\n', '[dependencies]\nworth-store.workspace = true\n', 'userland package depends on worth-store'),
 ("userland json", 'packages/worth-review-pkg/Cargo.toml', '[dependencies]\n', '[dependencies]\nserde_json = "1"\n', 'serde_json is banned behind the consumer facade'),
 ("userland renamed core", 'packages/worth-review-pkg/Cargo.toml', '[dependencies]\n', '[dependencies]\nstore = { package = "worth-store", path = "../../crates/worth-store" }\n', 'userland package depends on worth-store'),
 ("userland renamed json", 'packages/worth-review-pkg/Cargo.toml', '[dependencies]\n', '[dependencies]\njson = { package = "serde_json", version = "1" }\n', 'serde_json is banned behind the consumer facade'),
 ("inline warn", 'crates/worth-exec/src/budget.rs', '\nuse ', '\n#[inline]\npub fn big() {\n' + '    let _ = 1;\n'*26 + '}\nuse ', 'warning: crates/worth-exec/src/budget.rs:'),
]
# Typed rows, sealed security structs, capability proofs, address identity.
RAW = 'raw positional system-row access'
SEALED = 'hides fields; name every field'
cases += [
 ("raw cell get", 'crates/worth-relational/src/view/fingerprint.rs', '\nuse ',
  '\nfn grant_window(row: &RowVersion) -> bool { matches!(row.cell().get(6), Some(_)) }\nuse ', RAW),
 ("raw cell index", 'crates/worth-relational/src/home/keyed.rs', '\nuse ',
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
 ("receipt at caller clock", 'crates/worth-relational/src/home/keyed.rs', '\nuse ',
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
 ("hashmap outside 1-13", None, {'crates/worth-net/Cargo.toml': NET_MANIFEST,
                                 'crates/worth-net/src/lib.rs': 'use std::collections::HashSet;\n'},
  'crates/worth-net', 'crates/worth-net/src/lib.rs:1: hash collections'),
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
# Intra-package module DAG: worth-id and worth-store are acyclic.
CYCLE = 'module cycle'
cases += [
 ("module 2-cycle", [('crates/worth-id/src/entity.rs', '\nuse std::fmt;', '\nuse std::fmt;\nuse crate::names::PackageName;'),
                     ('crates/worth-id/src/names.rs', '\nuse std::fmt;', '\nuse std::fmt;\nuse crate::entity::TableId;')],
  None, None, 'crates/worth-id/src: module cycle entity -> names -> entity (entity.rs:'),
 ("module 3-cycle", [('crates/worth-id/src/band.rs', '\n\n', '\n\nuse crate::{names::{BranchId, HomeId}, Error};\n'),
                     ('crates/worth-id/src/width.rs', '\n\n', '\n\nuse crate::band::package_in_band;\n')],
  None, None, 'crates/worth-id/src: module cycle band -> names -> width -> band'),
 ("module super back edge", [('crates/worth-store/src/wal/frame.rs', '\nuse crate::Error;', '\nuse crate::Error;\nuse crate::blob::BlobId;'),
                             ('crates/worth-store/src/blob/gc.rs', '\nuse std::collections::BTreeSet;',
                              '\nuse std::collections::BTreeSet;\nuse super::super::wal::Frame;')],
  None, None, 'crates/worth-store/src: module cycle blob -> wal -> blob (blob/gc.rs:'),
]
# A path through a crate-root re-export is an edge to the module that owns
# the name: ledger -> kernel is real, so kernel naming a ledger item through
# the root closes a cycle whichever form the root binds it in.
EXEC_LIB, EXEC_KERNEL = 'crates/worth-exec/src/lib.rs', 'crates/worth-exec/src/kernel/mod.rs'
LEDGER_EXPORT = 'pub use ledger::{ChargedBytes, WorkLedger};'
KERNEL_CYCLE = 'crates/worth-exec/src: module cycle kernel -> ledger -> kernel (kernel/mod.rs:'
cases += [
 ("re-export cycle", [(EXEC_LIB, LEDGER_EXPORT, LEDGER_EXPORT + '\npub(crate) use ledger::Spend;'),
                      (EXEC_KERNEL, '\nmod cartesian;', '\nmod cartesian;\nuse crate::Spend;')],
  None, None, KERNEL_CYCLE),
 ("renamed grouped re-export cycle", [(EXEC_LIB, LEDGER_EXPORT, 'pub use ledger::{ChargedBytes, WorkLedger as Ledger, spend::Span};'),
                                      (EXEC_KERNEL, '\nmod cartesian;', '\nmod cartesian;\nfn span() -> crate::Span { todo!() }')],
  None, None, KERNEL_CYCLE),
 ("glob re-export cycle", [(EXEC_LIB, LEDGER_EXPORT, 'use ledger::*;'),
                           (EXEC_KERNEL, '\nmod cartesian;', '\nmod cartesian;\nuse crate::{Error, WorkLedger};')],
  None, None, KERNEL_CYCLE),
 ("super re-export cycle", EXEC_KERNEL, '\nmod cartesian;', '\nmod cartesian;\nuse super::ChargedBytes;', KERNEL_CYCLE),
 ("error module path not exempt", 'crates/worth-id/src/names.rs', '\nuse std::fmt;',
  '\nuse std::fmt;\nuse crate::error::Error;', 'crates/worth-id/src: module cycle'),
 ("error re-exported from another module not exempt",
  [('crates/worth-id/src/lib.rs', 'pub use error::Error;', 'pub use stamp::Error;'),
   ('crates/worth-id/src/names.rs', '\nuse std::fmt;', '\nuse std::fmt;\nuse crate::Error;')],
  None, None, 'crates/worth-id/src: module cycle names -> stamp -> names (names.rs:'),
 ("stale error exemption", 'crates/worth-id/src/error.rs', 'use crate::{HomeId, HomeIncarnation};', '',
  'crates/worth-id/src: `error` is a leaf module; drop the package from ERROR_EDGE_EXEMPT'),
]
# Manifests by real package name; lint configuration that checks itself.
REOPEN = 're-opens a workspace-denied lint'
cases += [
 ("renamed dependency", 'crates/worth-ptree/Cargo.toml', '[dependencies]\n',
  '[dependencies]\nvalue = { package = "worth-value", path = "../worth-value" }\n',
  'worth-value is not an allowed dependency of worth-ptree'),
 ("renamed workspace dependency", [('Cargo.toml', '[workspace.dependencies]\n',
                                    '[workspace.dependencies]\nvalues = { package = "worth-value", path = "crates/worth-value" }\n'),
                                   ('crates/worth-ptree/Cargo.toml', '[dependencies]\n', '[dependencies]\nvalues.workspace = true\n')],
  None, None, 'worth-value is not an allowed dependency of worth-ptree'),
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

# Every relational root export has a host caller or a listed reason.
cases += [
 ("dead export", 'crates/worth-relational/src/lib.rs', 'pub use worth_ptree::Aabb;',
  'pub use worth_ptree::Aabb;\npub use rows::RESERVED_CLUSTERS;', 'never names it'),
 ("stale export allowance", 'crates/worth-query-host/src/journal/mod.rs', '\nuse ',
  '\nfn noted(_: &worth_relational::CommitNote<\'_>) {}\nuse ', 'now names'),
]


# The front door keeps no shadow of spine truth, and reads the spine through
# one door that hands out a view with the posture it was disclosed under.
SHADOW = 'durable host shadow state'
UNLISTED = 'is not listed application-level host metadata'
DIRECT = 'outside `Core::fenced_read`'
cases += [
 ("host posture shadow record", 'crates/worth-query-host/src/journal/mod.rs', '\nuse ',
  '\nstruct Ledger;\nimpl Ledger { const SPACE: &\'static str = "worth.host.posture.authority"; }\nuse ', SHADOW),
 ("host receipt shadow record", 'crates/worth-query-host/src/write/keyed.rs', '\nuse ',
  '\nconst SPACE: &\'static str = "worth.host.keyed-receipt";\nuse ', SHADOW),
 ("host unlisted record", 'crates/worth-query-host/src/compute/mod.rs', '\nuse ',
  '\nconst SPACE: &\'static str = "worth.host.app-cache";\nuse ', UNLISTED),
 ("direct spine view", 'crates/worth-query-host/src/session/log.rs', '\nuse ',
  '\nfn peek(core: &Core) { let _ = core.rel.view(MAIN, todo!(), None); }\nuse ', DIRECT),
 ("direct spine posture", 'crates/worth-query-host/src/watch/pacer.rs', '\nuse ',
  '\nfn peek(core: &Core) { let _ = core.rel.posture(MAIN, todo!()); }\nuse ', DIRECT),
]
controls += [
 ("prose naming a direct view", 'crates/worth-query-host/src/session/log.rs', '\nuse ',
  '\n// never `core.rel.view(` here\nconst NOTE: &str = "core.rel.view(";\nuse ', DIRECT),
 ("a literal that is no record space", 'crates/worth-query-host/src/journal/mod.rs', '\nuse ',
  '\nconst LABEL: &\'static str = "worth.host.posture";\nuse ', SHADOW),
]

def edit(rel, old, new):
    """Apply one edit; return the restore action."""
    path = P(rel); text = path.read_text()
    if callable(old):
        changed = old(text)
        assert changed != text, (rel, 'mutant changed nothing')
    else:
        assert old in text, (rel, old)
        changed = text.replace(old, new, 1)
    path.write_text(changed)
    return lambda: path.write_text(text)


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
    restores = [edit(*e) for e in (rel if isinstance(rel, list) else [(rel, old, new)])]
    out = run()
    for restore in reversed(restores):
        restore()
    return out


fails = 0
for label, rel, old, new, expect in cases:
    out = mutate(rel, old, new)
    hit = hits(out, expect) > hits(base, expect)
    fails += not hit
    print(('KILLED ' if hit else 'SURVIVED ') + label + ('' if hit else '\n' + out[-600:]))
for label, rel, old, new, absent in controls:
    out = mutate(rel, old, new)
    held = hits(out, absent) == hits(base, absent)
    fails += not held
    print(('HELD ' if held else 'FLAGGED ') + label + ('' if held else '\n' + out[-600:]))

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

# Blast radius follows declared dependencies: once worth-exec also declares
# worth-id, worth-id gains exactly one dependent, and its blast grows by exactly
# worth-exec's prod LOC (worth-exec's own dependents already reach worth-id).
def radius_rows(out):
    rows = {}
    for line in out.splitlines():
        cells = [c.strip().replace(',', '') for c in line.split('|')[1:-1]]
        if len(cells) == 4 and cells[0].startswith('worth-'):
            rows[cells[0]] = tuple(int(c) for c in cells[1:])
    return rows
blast_args = [sys.executable, str(S/'tools/v2_guard.py'), '--blast-radius']
before = radius_rows(subprocess.run(blast_args, capture_output=True, text=True).stdout)
exec_manifest = P('crates/worth-exec/Cargo.toml'); text = exec_manifest.read_text()
assert '[dependencies]' not in text and 'worth-id' not in text, 'blast-radius plant must add a new edge'
exec_manifest.write_text(text.replace('[dev-dependencies]\n', '[dependencies]\nworth-id.workspace = true\n\n[dev-dependencies]\n', 1))
radius = subprocess.run(blast_args, capture_output=True, text=True).stdout
exec_manifest.write_text(text)
after = radius_rows(radius)
id_before, id_after, exec_loc = before['worth-id'], after['worth-id'], before['worth-exec'][0]
blast_hit = (id_after[1] == id_before[1] + 1 and id_after[2] == id_before[2] + exec_loc
             and 'critical path (LOC):' in radius)
fails += not blast_hit
print(('KILLED ' if blast_hit else 'SURVIVED ') + 'blast radius' + ('' if blast_hit else '\n' + radius[-600:]))
# A cyclic manifest is reported, not a recursion crash.
id_manifest = P('crates/worth-id/Cargo.toml'); id_text = id_manifest.read_text()
exec_manifest.write_text(text.replace('[dev-dependencies]\n', '[dependencies]\nworth-id.workspace = true\n\n[dev-dependencies]\n', 1))
id_manifest.write_text(id_text.replace('[lints]', '[dependencies]\nworth-exec.workspace = true\n\n[lints]', 1) if '[dependencies]' not in id_text
                       else id_text.replace('[dependencies]\n', '[dependencies]\nworth-exec.workspace = true\n', 1))
cyclic = subprocess.run([sys.executable, str(S/'tools/v2_guard.py'), '--blast-radius'], capture_output=True, text=True)
exec_manifest.write_text(text); id_manifest.write_text(id_text)
cycle_hit = 'dependency cycle through' in cyclic.stdout and 'Traceback' not in cyclic.stderr and cyclic.returncode == 1
fails += not cycle_hit
print(('KILLED ' if cycle_hit else 'SURVIVED ') + 'blast radius cycle' + ('' if cycle_hit else '\n' + (cyclic.stdout + cyclic.stderr)[-600:]))
print('survivors:', fails); sys.exit(1 if fails else 0)
