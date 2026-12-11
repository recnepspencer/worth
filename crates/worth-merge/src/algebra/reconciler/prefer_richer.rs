//! Prefer-richer: a written value beats a cleared or absent one, and only
//! two different written values conflict.

#[cfg(verus_keep_ghost)]
use super::lww::won;
use super::lww::Winner;
use crate::algebra::canonical_bytes::same_bytes;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One side's state of a prefer-richer field, poorest first.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum FieldPresence {
        /// Never written.
        Absent,
        /// Written, then cleared.
        Clear,
        /// Holds these canonical bytes.
        Present(Vec<u8>),
    }

    /// What a prefer-richer merge decides.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum RicherOutcome {
        /// This side's state stands.
        Merged(Winner),
        /// Both sides wrote, and they wrote different bytes.
        Conflict,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn same_presence(left: FieldPresence, right: FieldPresence) -> bool {
        match (left, right) {
            (FieldPresence::Absent, FieldPresence::Absent) => true,
            (FieldPresence::Clear, FieldPresence::Clear) => true,
            (FieldPresence::Present(l), FieldPresence::Present(r)) => l@ == r@,
            _ => false,
        }
    }

    /// The whole meaning of a prefer-richer merge; `None` is a conflict.
    /// A side that kept the base yields to the other. When both sides
    /// changed, `Present` beats `Clear` beats `Absent`.
    pub open spec fn richer(
        base: FieldPresence, target: FieldPresence, source: FieldPresence,
    ) -> Option<FieldPresence> {
        if same_presence(target, source) {
            Some(target)
        } else if same_presence(target, base) {
            Some(source)
        } else if same_presence(source, base) {
            Some(target)
        } else {
            match (target, source) {
                (FieldPresence::Present(_), FieldPresence::Present(_)) => None,
                (FieldPresence::Present(_), _) => Some(target),
                (_, FieldPresence::Present(_)) => Some(source),
                (FieldPresence::Clear, _) => Some(target),
                _ => Some(source),
            }
        }
    }

    pub open spec fn same_answer(left: Option<FieldPresence>, right: Option<FieldPresence>) -> bool {
        match (left, right) {
            (None, None) => true,
            (Some(l), Some(r)) => same_presence(l, r),
            _ => false,
        }
    }

    pub open spec fn outcome_meaning(
        outcome: RicherOutcome, target: FieldPresence, source: FieldPresence,
    ) -> Option<FieldPresence> {
        match outcome {
            RicherOutcome::Merged(winner) => Some(won(winner, target, source)),
            RicherOutcome::Conflict => None,
        }
    }

    /// Exchanging the sides keeps the same answer.
    pub proof fn lemma_richer_commutative(base: FieldPresence, a: FieldPresence, b: FieldPresence)
        ensures same_answer(richer(base, a, b), richer(base, b, a)),
    {
    }

    /// Two sides in the same state merge to it.
    pub proof fn lemma_richer_idempotent(base: FieldPresence, a: FieldPresence)
        ensures richer(base, a, a) == Some(a),
    {
    }

    /// A side that wrote a value beats a side that is absent or cleared,
    /// whichever side it is.
    pub proof fn lemma_richer_enrichment_dominates(
        base: FieldPresence, written: FieldPresence, poorer: FieldPresence,
    )
        requires written is Present, !same_presence(written, base), !(poorer is Present),
        ensures
            richer(base, written, poorer) == Some(written),
            same_answer(richer(base, poorer, written), Some(written)),
    {
    }

    /// The merge conflicts exactly when both sides changed the field to
    /// different written values.
    pub proof fn lemma_richer_conflict_exact(base: FieldPresence, a: FieldPresence, b: FieldPresence)
        ensures
            richer(base, a, b) is None <==> (a is Present && b is Present
                && !same_presence(a, b) && !same_presence(a, base) && !same_presence(b, base)),
    {
    }
}

verus_fn! {
    fn is_same_presence(left: &FieldPresence, right: &FieldPresence) -> (same: bool);
    ensures { same == same_presence(*left, *right), }
    body {
        match (left, right) {
            (FieldPresence::Absent, FieldPresence::Absent)
            | (FieldPresence::Clear, FieldPresence::Clear) => true,
            (FieldPresence::Present(l), FieldPresence::Present(r)) => same_bytes(l, r),
            _ => false,
        }
    }
}

verus_fn! {
    /// Merge one prefer-richer field against its base.
    ///
    /// A one-sided change stands, a clear included. When both sides changed,
    /// a written value beats a cleared or absent one and `Clear` beats
    /// `Absent`; only two different written values conflict.
    pub fn reconcile_prefer_richer(
        base: &FieldPresence,
        target: &FieldPresence,
        source: &FieldPresence,
    ) -> (outcome: RicherOutcome);
    ensures { same_answer(outcome_meaning(outcome, *target, *source), richer(*base, *target, *source)), }
    body {
        if is_same_presence(target, source) || is_same_presence(source, base) {
            RicherOutcome::Merged(Winner::Target)
        } else if is_same_presence(target, base) {
            RicherOutcome::Merged(Winner::Source)
        } else {
            match (target, source) {
                (FieldPresence::Present(_), FieldPresence::Present(_)) => RicherOutcome::Conflict,
                (FieldPresence::Present(_), _) => RicherOutcome::Merged(Winner::Target),
                (_, FieldPresence::Present(_)) => RicherOutcome::Merged(Winner::Source),
                (FieldPresence::Clear, _) => RicherOutcome::Merged(Winner::Target),
                (FieldPresence::Absent, _) => RicherOutcome::Merged(Winner::Source),
            }
        }
    }
}
