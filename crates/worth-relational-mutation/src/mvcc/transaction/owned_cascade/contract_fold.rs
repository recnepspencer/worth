//! The accumulator carries all vetoes across the endpoint contract group.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

macro_rules! record_contract {
    ($seen_cascade:expr, $seen_veto:expr, $cascade:expr, $veto:expr) => {
        ($seen_cascade || $cascade, $seen_veto || $veto)
    };
}

#[cfg(not(verus_keep_ghost))]
pub(super) fn record(
    seen_cascade: bool,
    seen_veto: bool,
    cascade: bool,
    veto: bool,
) -> (bool, bool) {
    record_contract!(seen_cascade, seen_veto, cascade, veto)
}

#[cfg(verus_keep_ghost)]
verus! {
    pub fn record(seen_cascade: bool, seen_veto: bool, cascade: bool, veto: bool)
        -> (result: (bool, bool))
        ensures
            result.0 <==> (seen_cascade || cascade),
            !result.1 <==> (!seen_veto && !veto),
    {
        record_contract!(seen_cascade, seen_veto, cascade, veto)
    }
}
