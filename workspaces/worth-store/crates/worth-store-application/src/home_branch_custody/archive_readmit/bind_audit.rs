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
