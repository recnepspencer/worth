//! Classify endpoint deletion contracts and their incidence on an owned closure.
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

macro_rules! classify_incidence {
    ($inside:expr, $restricts:expr, $requires_removal:expr) => {
        (
            !$inside && $restricts,
            $inside && ($restricts || $requires_removal),
        )
    };
}

#[cfg(not(verus_keep_ghost))]
pub(super) fn incidence(inside: bool, restricts: bool, requires_removal: bool) -> (bool, bool) {
    classify_incidence!(inside, restricts, requires_removal)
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
    pub fn incidence(inside: bool, restricts: bool, requires_removal: bool)
        -> (result: (bool, bool))
        ensures
            result.0 <==> (!inside && restricts),
            result.1 <==> (inside && (restricts || requires_removal)),
            !(result.0 && result.1),
    {
        classify_incidence!(inside, restricts, requires_removal)
    }
}
