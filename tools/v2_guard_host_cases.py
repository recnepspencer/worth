"""The v2_guard self-test cases for the host's shadow-state and fenced-read rules.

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
REGISTRY = 'crates/worth-relational/src/home/record_edit.rs'
HOST_CASES = [
 ("registry shadow record", REGISTRY, '"worth.host.branch-name"', '"worth.host.grant"', SHADOW),
 ("unlisted registry space", REGISTRY, '"worth.host.history-boundary"', '"worth.host.cache"', UNLISTED),
 ("indirect registry space", REGISTRY, '"worth.host.bookmark"', 'concat!("worth.host.", "bookmark")', NOT_LITERAL),
 ("host posture shadow record", 'crates/worth-query-host/src/history/lines.rs', '\nuse ',
  '\nstruct Ledger;\nimpl Ledger { const SPACE: &\'static str = "worth.host.posture.authority"; }\nuse ', SHADOW),
 ("host receipt shadow record", 'crates/worth-query-host/src/write/keyed.rs', '\nuse ',
  '\nconst SPACE: &\'static str = "worth.host.keyed-receipt";\nuse ', SHADOW),
 ("host unlisted record", 'crates/worth-query-host/src/compute/mod.rs', '\nuse ',
  '\nconst SPACE: &\'static str = "worth.host.app-cache";\nuse ', UNLISTED),
 ("host space built by a macro", 'crates/worth-query-host/src/history/lines.rs', '\nuse ',
  '\nconst SPACE: &str = concat!("worth.host.", "com", "mit");\nuse ', NOT_LITERAL),
 ("host space through a constant", 'crates/worth-query-host/src/history/lines.rs', '\nuse ',
  '\nconst NAME: &str = "worth.host.posture";\nconst SPACE: &str = NAME;\nuse ', NOT_LITERAL),
 ("host space typed without 'static", 'crates/worth-query-host/src/history/lines.rs', '\nuse ',
  '\nconst SPACE: &str = "worth.host.posture";\nuse ', SHADOW),
 ("direct spine view", 'crates/worth-query-host/src/session/log.rs', '\nuse ',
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
 ("prose naming a direct view", 'crates/worth-query-host/src/session/log.rs', '\nuse ',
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
