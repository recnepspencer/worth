//! The validity gate for an audit emitted as part of a Store settlement.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
macro_rules! audit_gate {
    (($valid:ident, $principal:ident, $revision:ident) -> $bound:ident; $body:block) => {
        verus! {
            pub fn bind_audit_emission($valid: bool, $principal: bool, $revision: bool) -> ($bound: bool)
                ensures $bound == ($valid && $principal && $revision)
            $body
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! audit_gate {
    (($valid:ident, $principal:ident, $revision:ident) -> $bound:ident; $body:block) => {
        pub fn bind_audit_emission($valid: bool, $principal: bool, $revision: bool) -> bool $body
    };
}

audit_gate! { (valid, principal, revision) -> bound; { valid && principal && revision } }

#[cfg(test)]
#[test]
fn audit_binding_trace_covers_every_input() {
    use std::fmt::Write as _;
    let mut trace = String::new();
    for valid in [false, true] {
        for principal in [false, true] {
            for revision in [false, true] {
                let bound = bind_audit_emission(valid, principal, revision);
                assert_eq!(bound, (valid, principal, revision) == (true, true, true));
                writeln!(trace, "{{\"valid\":{valid},\"principal\":{principal},\"revision\":{revision},\"bound\":{bound}}}").unwrap();
            }
        }
    }
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        std::fs::write(
            std::path::PathBuf::from(dir).join("archive_audit.ndjson"),
            trace,
        )
        .expect("write the production audit binding outcomes");
    }
}
