"""The v2_guard self-test cases for the host's shadow-state and fenced-read rules,
and for the unit locks service packages may not hold.

`tools/v2_guard_selftest.py` plants each case in its scratch copy: a case must
be reported, a control must not.
"""

# The front door keeps no shadow of spine truth, and reads the spine through
# one door that hands out a view with the posture it was disclosed under.
SHADOW = 'durable host shadow state'
UNLISTED = 'is not listed application-level host metadata'
DIRECT = 'outside `Core::open_view`'
WRITE_DOOR = 'outside `Core::open_tx`'
BUILT = 'builds a `DisclosedField` outside worth-authz'
NOT_LITERAL = 'must be one plain string literal'
REGISTRY = 'crates/worth-home/src/record_edit.rs'
HOST_CASES = [
 ("registry shadow record", REGISTRY, '"worth.host.branch-name"', '"worth.host.grant"', SHADOW),
 ("unlisted registry space", REGISTRY, '"worth.host.history-boundary"', '"worth.host.cache"', UNLISTED),
 ("indirect registry space", REGISTRY, '"worth.host.bookmark"', 'concat!("worth.host.", "bookmark")', NOT_LITERAL),
 ("host posture shadow record", 'crates/worth-query-host/src/history/lines.rs', '\nuse ',
  '\nstruct Ledger;\nimpl Ledger { const SPACE: &\'static str = "worth.host.posture.authority"; }\nuse ', SHADOW),
 ("host receipt shadow record", 'crates/worth-query-host/src/write/keyed.rs', '\nuse ',
  '\nconst SPACE: &\'static str = "worth.host.keyed-receipt";\nuse ', SHADOW),
 ("host unlisted record", 'crates/worth-query-host/src/session/merges.rs', '\nuse ',
  '\nconst SPACE: &\'static str = "worth.host.app-cache";\nuse ', UNLISTED),
 ("host space built by a macro", 'crates/worth-query-host/src/history/lines.rs', '\nuse ',
  '\nconst SPACE: &str = concat!("worth.host.", "com", "mit");\nuse ', NOT_LITERAL),
 ("host space through a constant", 'crates/worth-query-host/src/history/lines.rs', '\nuse ',
  '\nconst NAME: &str = "worth.host.posture";\nconst SPACE: &str = NAME;\nuse ', NOT_LITERAL),
 ("host space typed without 'static", 'crates/worth-query-host/src/history/lines.rs', '\nuse ',
  '\nconst SPACE: &str = "worth.host.posture";\nuse ', SHADOW),
 ("direct spine view", 'crates/worth-query-host/src/session/branches.rs', '\nuse ',
  '\nfn peek(core: &Core) { let _ = core.rel.view(MAIN, todo!(), None); }\nuse ', DIRECT),
 ("direct spine posture", 'crates/worth-query-host/src/live/demand.rs', '\nuse ',
  '\nfn peek(core: &Core) { let _ = core.rel.posture(MAIN, todo!()); }\nuse ', DIRECT),
 ("authenticated transaction beside the write door", 'crates/worth-query-host/src/write/act.rs', '\nuse ',
  '\nfn sneak(core: &Core) { let _ = core.rel.begin(MAIN, Some(todo!())); }\nuse ', WRITE_DOOR),
 ("a withheld field decided by the host", 'crates/worth-query-host/src/session/records.rs', '\nuse ',
  '\nfn decide() -> Option<worth_authz::DisclosedField> { Some(worth_authz::DisclosedField::Withheld) }\nuse ', BUILT),
 ("a value field built by the spine", 'crates/worth-relational/src/view/commit_meta.rs', '\nuse ',
  '\nfn built(v: Value) -> DisclosedField { DisclosedField::Value(v) }\nuse ', BUILT),
 ("a field built through a path", 'crates/worth-devtools/src/field.rs', '\nuse ',
  '\nfn built() -> Vec<Option<worth_authz::DisclosedField>> { vec![None].into_iter().map(|_: Option<()>| Some(worth_authz::DisclosedField::Withheld)).collect() }\nuse ', BUILT),
]
HOST_CONTROLS = [
 ("prose naming a direct view", 'crates/worth-query-host/src/session/branches.rs', '\nuse ',
  '\n// never `core.rel.view(` here\nconst NOTE: &str = "core.rel.view(";\nuse ', DIRECT),
 ("an unauthenticated home transaction", 'crates/worth-query-host/src/write/act.rs', '\nuse ',
  '\nfn home_rows(core: &Core) { let _ = core.rel.begin(MAIN, None); }\nuse ', WRITE_DOOR),
 ("a disclosed field matched by an arm", 'crates/worth-query-host/src/session/records.rs', '\nuse ',
  '\nfn seen(f: &worth_authz::DisclosedField) -> bool { match f { worth_authz::DisclosedField::Withheld => false,\n worth_authz::DisclosedField::Redacted(_)\n | worth_authz::DisclosedField::Revealable(_) => true, _ => true } }\nuse ', BUILT),
 ("a disclosed field bound by let-else", 'crates/worth-query-host/src/session/records.rs', '\nuse ',
  '\nfn held(f: Option<&worth_authz::DisclosedField>) { let Some(worth_authz::DisclosedField::Value(_)) = f else { return }; }\nuse ', BUILT),
 ("a literal that is no record space", 'crates/worth-query-host/src/history/lines.rs', '\nuse ',
  '\nconst LABEL: &\'static str = "worth.host.posture";\nuse ', SHADOW),
]
# A service package decides inside one home transaction; it holds no unit lock.
UNIT_LOCK = 'ad-hoc unit lock in a service package'
IDENTITY = 'crates/worth-sso/src/identity/mod.rs'
HOST_CASES += [
 ("service unit lock field", IDENTITY, '\nuse ', '\nstruct Standing { gate: std::sync::Mutex<()> }\nuse ', UNIT_LOCK),
 ("service unit lock built", IDENTITY, '\nuse ',
  '\nfn gate() -> impl Sized { std::sync::Mutex::new(()) }\nuse ', UNIT_LOCK),
 ("service unit read-write lock", IDENTITY, '\nuse ',
  '\nstruct Keys { changes: std::sync::Arc<std::sync::RwLock<()>> }\nuse ', UNIT_LOCK),
 ("service unit lock by turbofish", IDENTITY, '\nuse ',
  '\nfn gate() -> impl Sized { std::sync::Mutex::<()>::new(()) }\nuse ', UNIT_LOCK),
 ("userland unit lock", 'packages/bank-program/src/lib.rs', '#![forbid(unsafe_code)]\n',
  '#![forbid(unsafe_code)]\npub struct Gate(pub std::sync::Mutex<()>);\n', UNIT_LOCK),
]
HOST_CONTROLS += [
 ("a service lock guarding data", IDENTITY, '\nuse ',
  '\nstruct Cache { opened: std::sync::RwLock<Vec<u8>> }\nuse ', UNIT_LOCK),
 ("a core unit lock", 'crates/worth-exec/src/budget.rs', '\nuse ',
  '\nstruct Gate { lock: std::sync::Mutex<()> }\nuse ', UNIT_LOCK),
]
# CAD's large-geometry journey stands in for userland: facades only.
COURT = 'courts/cad-graph-court/tests/suite/large_geometry_spillover/'
NAMES = 'userland court names'
HOST_CASES += [
 ("userland court imports the log", COURT + 'twins.rs', '\nuse ', '\nuse worth_store::wal;\nuse ', f'{NAMES} worth_store'),
 ("userland court names a spill", COURT + 'bounds.rs', '\nuse ',
  '\nfn f(_: worth_relational::rows::spill::SpillRef) {}\nuse ', f'{NAMES} worth_relational'),
 ("userland court renames a core import", COURT + 'program.rs', '\nuse ', '\nuse ::worth_value as v;\nuse ', f'{NAMES} worth_value'),
 ("userland court json", 'courts/cad-graph-court/tests/suite/large_geometry_spillover.rs', '\nmod ',
  '\nfn f() -> serde_json::Value { todo!() }\nmod ', f'{NAMES} serde_json'),
 ("userland court reaches its model", COURT + 'scaling.rs', '\nuse ', '\nuse cad_graph_court::{schema, Allocated};\nuse ',
  f'{NAMES} cad_graph_court::schema'),
 ("userland court renames the store in a group", COURT + 'twins.rs', '\nuse ', '\nuse {worth_store as storage};\nuse ',
  f'{NAMES} worth_store'),
 ("userland court aliases its court", COURT + 'scaling.rs', '\nuse ', '\nuse cad_graph_court as cg;\nuse ',
  f'{NAMES} cad_graph_court other than'),
 ("userland court globs its court", COURT + 'cost.rs', '\nuse ', '\nuse cad_graph_court::*;\nuse ',
  f'{NAMES} cad_graph_court other than'),
 ("userland court renames another court", COURT + 'bounds.rs', '\nuse ', '\nextern crate store_perf_court as perf;\nuse ',
  f'{NAMES} store_perf_court'),
]
HOST_CONTROLS += [
 ("prose naming the store in a userland court", COURT + 'twins.rs', '\nuse ',
  '\n// worth_store::wal stays out of reach\nconst NOTE: &str = "worth_store::wal";\nuse ', NAMES),
 ("a local named after a crate inside a longer identifier", COURT + 'twins.rs', '\nuse ',
  '\nconst MY_WORTH_STORE: u8 = 0;\nfn not_worth_store_x() {}\nuse ', NAMES),
]

ANSWER_DIGEST = 'stored *_digest field on an answer'
JOB_VIEWER = 'JobHost status requires a viewer session'
JOB_HOST = 'crates/worth-jobs/src/host.rs'
APP = 'packages/bank-program/src/lib.rs'
HOST_CASES += [
 ("stored answer digest", APP, '\nuse ',
  '\n#[worth(name = "app.finding", answers = Analyze)]\npub struct Finding { pub input_digest: [u8; 32] }\nuse ', ANSWER_DIGEST),
 ("viewer-less job status", JOB_HOST, '\nuse ',
  '\nimpl<P> JobHost<P> { pub fn status_of(&self, job: JobId) -> Result<JobStatus, Error> {} }\nuse ', JOB_VIEWER),
 ("viewer-less job watch", JOB_HOST, '\nuse ',
  '\nimpl<P> JobHost<P> { pub fn watch(&self, job: JobId) {} }\nuse ', JOB_VIEWER),
]
HOST_CONTROLS += [
 ("ordinary digest", APP, '\nuse ',
  '\n#[worth(name = "app.part")] pub struct Part { input_digest: [u8; 32] }\nuse ', ANSWER_DIGEST),
 ("viewer-bound job status", JOB_HOST, '\nuse ',
  '\nimpl<P> JobHost<P> { pub fn status(&self, who: &crate::Session<P>, job: JobId) {} }\nuse ', JOB_VIEWER),
]
