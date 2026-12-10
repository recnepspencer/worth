"""The v2_guard self-test cases for the host's shadow-state and fenced-read rules.

`tools/v2_guard_selftest.py` plants each case in its scratch copy: a case must
be reported, a control must not.
"""

# The front door keeps no shadow of spine truth, and reads the spine through
# one door that hands out a view with the posture it was disclosed under.
SHADOW = 'durable host shadow state'
UNLISTED = 'is not listed application-level host metadata'
DIRECT = 'outside `Core::fenced_read`'
NOT_LITERAL = 'must be one plain string literal'
HOST_CASES = [
 ("host posture shadow record", 'crates/worth-query-host/src/journal/mod.rs', '\nuse ',
  '\nstruct Ledger;\nimpl Ledger { const SPACE: &\'static str = "worth.host.posture.authority"; }\nuse ', SHADOW),
 ("host receipt shadow record", 'crates/worth-query-host/src/write/keyed.rs', '\nuse ',
  '\nconst SPACE: &\'static str = "worth.host.keyed-receipt";\nuse ', SHADOW),
 ("host unlisted record", 'crates/worth-query-host/src/compute/mod.rs', '\nuse ',
  '\nconst SPACE: &\'static str = "worth.host.app-cache";\nuse ', UNLISTED),
 ("host space built by a macro", 'crates/worth-query-host/src/journal/mod.rs', '\nuse ',
  '\nconst SPACE: &str = concat!("worth.host.", "com", "mit");\nuse ', NOT_LITERAL),
 ("host space through a constant", 'crates/worth-query-host/src/journal/mod.rs', '\nuse ',
  '\nconst NAME: &str = "worth.host.posture";\nconst SPACE: &str = NAME;\nuse ', NOT_LITERAL),
 ("host space typed without 'static", 'crates/worth-query-host/src/journal/mod.rs', '\nuse ',
  '\nconst SPACE: &str = "worth.host.posture";\nuse ', SHADOW),
 ("direct spine view", 'crates/worth-query-host/src/session/log.rs', '\nuse ',
  '\nfn peek(core: &Core) { let _ = core.rel.view(MAIN, todo!(), None); }\nuse ', DIRECT),
 ("direct spine posture", 'crates/worth-query-host/src/watch/pacer.rs', '\nuse ',
  '\nfn peek(core: &Core) { let _ = core.rel.posture(MAIN, todo!()); }\nuse ', DIRECT),
]
HOST_CONTROLS = [
 ("prose naming a direct view", 'crates/worth-query-host/src/session/log.rs', '\nuse ',
  '\n// never `core.rel.view(` here\nconst NOTE: &str = "core.rel.view(";\nuse ', DIRECT),
 ("a literal that is no record space", 'crates/worth-query-host/src/journal/mod.rs', '\nuse ',
  '\nconst LABEL: &\'static str = "worth.host.posture";\nuse ', SHADOW),
]
