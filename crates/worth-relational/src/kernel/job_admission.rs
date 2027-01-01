//! Decisions shared by the worker, publication and viewer boundaries.
//! The home supplies observations from the actual committing frame.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

// Cargo inherits the relational kernel's shim. The standalone proof
// mounts the same shim when Verus verifies this file as its own root.
#[cfg(verus_keep_ghost)]
#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum JobDecision {
        Open,
        JobEnded,
        UnknownJob,
        LeaseExpired,
    }
}

verus_fn! {
    /// Once the same attempt and result have landed, only entry on the
    /// signed origin controls the receipt. A replay observes no evidence.
    /// A fresh publication requires both authority and positive evidence.
    pub fn job_access(replay: bool, authorized: bool, applicable: Option<bool>) -> (allowed: bool);
    ensures {
        replay ==> (allowed == authorized),
        !replay ==> (allowed == (authorized && applicable == Some(true))),
    }
    body {
        authorized && (replay || applicable == Some(true))
    }
}

verus_fn! {
    /// A staged publication has no live transport claim. Both paths need
    /// origin continuity and the actual result, including merge resolutions.
    pub fn job_admission(landing: bool, origin: bool, candidate: bool, authority: bool, live: bool, transport: bool) -> (result: JobDecision);
    ensures {
        (result == JobDecision::Open) == (origin && candidate && authority && live && (landing || transport)),
        (result == JobDecision::JobEnded) == (!origin || !candidate || !authority || !live),
        (result == JobDecision::LeaseExpired) == (origin && candidate && authority && live && !landing && !transport),
    }
    body {
        if !job_access(false, authority, Some(origin && candidate)) || !live {
            JobDecision::JobEnded
        } else if !landing && !transport {
            JobDecision::LeaseExpired
        } else {
            JobDecision::Open
        }
    }
}

verus_fn! {
    /// Both halves of the recorded evidence digest and the typed subject
    /// must agree. No option supplied by a dispatcher enters this comparison.
    pub(crate) fn job_binding(recorded: (u128, u128, u128), observed: (u128, u128, u128), speculative: bool) -> (bound: bool);
    ensures {
        bound == (!speculative && recorded == observed),
    }
    body {
        !speculative && recorded.0 == observed.0
            && recorded.1 == observed.1 && recorded.2 == observed.2
    }
}

verus_fn! {
    /// A heartbeat supersedes the prior deadline even within one generation.
    pub fn job_attempt(issued: u64, fenced: u64, presented: u64, until: i64, claimed: i64) -> (current: bool);
    ensures {
        current == (issued == presented && presented > fenced && until == claimed),
    }
    body {
        issued == presented && presented > fenced && until == claimed
    }
}

verus_fn! {
    /// The transport interval is open at its right endpoint.
    pub(crate) fn job_timely(now: i64, until: i64) -> (live: bool);
    ensures { live == (now < until), }
    body { now < until }
}

verus_fn! {
    pub fn job_disclosure(present: bool, requester: bool, access: bool) -> (result: JobDecision);
    ensures {
        (result == JobDecision::Open) == (present && requester && access),
        (result == JobDecision::UnknownJob) == (!present || !requester || !access),
    }
    body {
        if present && requester && access { JobDecision::Open } else { JobDecision::UnknownJob }
    }
}

verus_fn! {
    /// The digest's preimage preserves the full answer-row identity. Digest
    /// collision resistance is an assumption outside the decision kernel.
    pub fn job_identity(branch: u64, destination: u64, operation: u64, row: [u8; 16]) -> (key: (u64, u64, u64, [u8; 16]));
    ensures {
        key.0 == branch, key.1 == destination, key.2 == operation, key.3 == row,
    }
    body { (branch, destination, operation, row) }
}
