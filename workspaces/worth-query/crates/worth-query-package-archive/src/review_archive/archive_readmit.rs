//! Exact equality gates used after archive framing. Hashing and trust policy
//! are separate inputs to the readmission boundary.

#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
macro_rules! archive_gate {
    ($name:ident($($input:ident),*) -> $answer:ident; ensures { $($predicate:tt)* } body $body:block) => {
        verus! {
            pub fn $name($($input: bool),*) -> ($answer: bool)
                ensures $($predicate)*
            $body
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! archive_gate {
    ($name:ident($($input:ident),*) -> $answer:ident; ensures { $($predicate:tt)* } body $body:block) => { pub fn $name($($input: bool),*) -> bool $body };
}

archive_gate! {
    verify_packet_digest_and_epoch(digest_matches, epoch_matches) -> accepted;
    ensures { accepted == (digest_matches && epoch_matches), }
    body { digest_matches && epoch_matches }
}
