//! Verified admission laws for per-field write authority (`written_by` /
//! `initial`), subaction composition, and action-vs-governance record
//! separation.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    /// Decides whether a field slot write is permitted under per-field write
    /// authority (`written_by(...)`) and `initial = ...` rules.
    ///
    /// - A program transition may write any slot.
    /// - An unguarded field with no initial value is open to any action that
    ///   declares a write to that row or field.
    /// - An unguarded field with an initial value must match that initial on
    ///   row birth, and may be updated freely thereafter.
    /// - A `written_by`-guarded field may be written by a listed writer (or,
    ///   on row birth only, initialized to its declared `initial` value).
    pub fn admit_slot_write(
        is_transition: bool,
        has_writers: bool,
        writer_authorized: bool,
        has_initial: bool,
        is_born: bool,
        matches_initial: bool,
    ) -> (allowed: bool);
    ensures {
        is_transition ==> allowed,
        (!is_transition && has_writers && !writer_authorized && (!is_born || !has_initial || !matches_initial))
            ==> !allowed,
        (!is_transition && !has_writers && has_initial && is_born && !matches_initial)
            ==> !allowed,
        allowed <==> (
            is_transition
                || (!has_writers && (!has_initial || !is_born || matches_initial))
                || (has_writers && (writer_authorized || (is_born && has_initial && matches_initial)))
        ),
    }
    body {
        is_transition
            || (!has_writers && (!has_initial || !is_born || matches_initial))
            || (has_writers && (writer_authorized || (is_born && has_initial && matches_initial)))
    }
}

verus_fn! {
    /// A subaction may be composed inside another action only when it requires
    /// neither quorum approval nor fresh-authentication step-up.
    /// The installed handler supplies its own subject, independent of
    /// the caller, even when several frames share the same transaction.
    pub fn admit_subaction(has_quorum: bool, has_fresh_auth: bool, _outer: Option<u128>, frame: u128) -> (bound: Option<u128>);
    ensures {
        (has_quorum || has_fresh_auth) ==> bound == None,
        (!has_quorum && !has_fresh_auth) ==> bound == Some(frame),
        bound.is_some() && _outer != Some(frame) ==> bound != _outer,
    }
    body {
        if !has_quorum && !has_fresh_auth { Some(frame) } else { None }
    }
}

verus_fn! {
    /// Action-written and governance-written records are strictly separated:
    /// a `GovernanceTx` writes only `governed` records, and an action `Draft`
    /// writes only action-written records.
    pub fn admit_record_writer(
        is_governance_tx: bool,
        is_governed_record: bool,
    ) -> (allowed: bool);
    ensures {
        allowed <==> (is_governance_tx == is_governed_record),
    }
    body {
        is_governance_tx == is_governed_record
    }
}
