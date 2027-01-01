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

verus_fn! {
    /// Pointwise confinement over attempts. A structural attempt (None)
    /// always requires row authority. No effective-change predicate can
    /// discharge a refused attempt, including an idempotent assignment.
    pub fn covers_attempt(same_row: bool, declared: Option<usize>, attempted: Option<usize>) -> (allowed: bool);
    ensures {
        allowed <==> same_row && (declared.is_none() || declared == attempted),
        attempted.is_none() && declared.is_some() ==> !allowed,
    }
    body {
        same_row && match declared {
            None => true,
            Some(slot) => match attempted { Some(actual) => actual == slot, None => false },
        }
    }
}

verus_fn! {
    /// A generated edit narrows ordinary declaration authority by verb.
    pub fn covers_edit(slot_covered: bool, declared: Option<u8>, attempted: u8) -> (allowed: bool);
    ensures {
        allowed <==> slot_covered && (declared.is_none() || declared == Some(attempted)),
    }
    body {
        slot_covered && match declared { None => true, Some(verb) => verb == attempted }
    }
}

verus_fn! {
    /// Equality of all 128 bits of the active principal, even for listed writers.
    pub fn binds_actor(actor: u128, supplied: u128) -> (allowed: bool);
    ensures { allowed <==> actor == supplied, }
    body { actor == supplied }
}
