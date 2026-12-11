//! Criss-cross merges: every maximal base must reach one result.

use super::additive_set::SetEntry;
use super::field::FieldOutcome;
use crate::algebra::signed_delta::{at_most, SignedDelta};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
verus! {
    /// Two results nothing later can tell apart.
    pub open spec fn effectively_equal(left: FieldOutcome, right: FieldOutcome) -> bool {
        match (left, right) {
            (FieldOutcome::Count(left), FieldOutcome::Count(right)) =>
                left.value() == right.value(),
            (FieldOutcome::Members(left), FieldOutcome::Members(right)) => left@ == right@,
            (FieldOutcome::Entries(left), FieldOutcome::Entries(right)) => left@ == right@,
            (FieldOutcome::Count(_), _) | (FieldOutcome::Members(_), _)
            | (FieldOutcome::Entries(_), _) | (_, FieldOutcome::Count(_))
            | (_, FieldOutcome::Members(_)) | (_, FieldOutcome::Entries(_)) => false,
            (left, right) => left == right,
        }
    }

    pub open spec fn all_agree(outcomes: Seq<FieldOutcome>) -> bool {
        forall|i: int, j: int| #![trigger outcomes[i], outcomes[j]]
            0 <= i < outcomes.len() && 0 <= j < outcomes.len()
                ==> effectively_equal(outcomes[i], outcomes[j])
    }
}

verus_loop_fn! {
    fn same_tags(left: &Vec<u64>, right: &Vec<u64>) -> (same: bool);
    ensures { same == (left@ == right@), }
    init {
        let mut index: usize = 0;
        if left.len() != right.len() {
            return false;
        }
    }
    while (index < left.len() && left.get(index) == right.get(index))
    invariant {
        left@.len() == right@.len(),
        index <= left@.len(),
        forall|i: int| 0 <= i < index ==> left@[i] == right@[i],
    }
    decreases { left.len() - index }
    step { index += 1; }
    after {
        let same = index == left.len();
        verified! { if same { assert(left@ =~= right@); } }
        same
    }
}

verus_fn! {
    fn same_entry(left: SetEntry, right: SetEntry) -> (same: bool);
    ensures { same == (left == right), }
    body { left.member == right.member && left.tag == right.tag }
}

verus_loop_fn! {
    fn same_entries(left: &Vec<SetEntry>, right: &Vec<SetEntry>) -> (same: bool);
    ensures { same == (left@ == right@), }
    init {
        let mut index: usize = 0;
        if left.len() != right.len() {
            return false;
        }
    }
    while (match (left.get(index), right.get(index)) {
        (Some(l), Some(r)) => same_entry(*l, *r),
        _ => false,
    })
    invariant {
        left@.len() == right@.len(),
        index <= left@.len(),
        forall|i: int| 0 <= i < index ==> left@[i] == right@[i],
    }
    decreases { left.len() - index }
    step { index += 1; }
    after {
        let same = index == left.len();
        verified! { if same { assert(left@ =~= right@); } }
        same
    }
}

verus_fn! {
    fn same_count(left: SignedDelta, right: SignedDelta) -> (same: bool);
    ensures { same == (left.value() == right.value()), }
    body { at_most(left, right) && at_most(right, left) }
}

verus_fn! {
    fn same_outcome(left: &FieldOutcome, right: &FieldOutcome) -> (same: bool);
    ensures { same == effectively_equal(*left, *right), }
    body {
        match (left, right) {
            (FieldOutcome::Count(left), FieldOutcome::Count(right)) => same_count(*left, *right),
            (FieldOutcome::Members(left), FieldOutcome::Members(right)) => same_tags(left, right),
            (FieldOutcome::Entries(left), FieldOutcome::Entries(right)) => {
                same_entries(left, right)
            }
            (FieldOutcome::Target, FieldOutcome::Target)
            | (FieldOutcome::Source, FieldOutcome::Source)
            | (FieldOutcome::BothModified, FieldOutcome::BothModified)
            | (FieldOutcome::ConcurrentAddRemove, FieldOutcome::ConcurrentAddRemove)
            | (FieldOutcome::SetRemovalForbidden, FieldOutcome::SetRemovalForbidden)
            | (FieldOutcome::CounterOutOfRange, FieldOutcome::CounterOutOfRange)
            | (FieldOutcome::HistoryUnavailable, FieldOutcome::HistoryUnavailable)
            | (FieldOutcome::AsymmetricComparator, FieldOutcome::AsymmetricComparator) => true,
            _ => false,
        }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    proof fn lemma_first_decides(outcomes: Seq<FieldOutcome>)
        requires
            outcomes.len() > 0,
            forall|i: int| #![trigger outcomes[i]] 0 <= i < outcomes.len() ==>
                effectively_equal(outcomes[0], outcomes[i]),
        ensures all_agree(outcomes),
    {
        assert forall|i: int, j: int| #![trigger outcomes[i], outcomes[j]]
            0 <= i < outcomes.len() && 0 <= j < outcomes.len() implies
            effectively_equal(outcomes[i], outcomes[j]) by {
            assert(effectively_equal(outcomes[0], outcomes[i]));
            assert(effectively_equal(outcomes[0], outcomes[j]));
        }
    }
}

verus_loop_fn! {
    /// Whether one subject has the same full result against every maximal base.
    ///
    /// No base agrees with nothing, so an empty list does not agree.
    pub fn check_all_bases_agree(outcomes: &Vec<FieldOutcome>) -> (agree: bool);
    ensures { agree == (outcomes@.len() > 0 && all_agree(outcomes@)), }
    init {
        let mut index: usize = 1;
        if outcomes.is_empty() {
            return false;
        }
    }
    while (index < outcomes.len() && match (outcomes.first(), outcomes.get(index)) {
        (Some(first), Some(outcome)) => same_outcome(first, outcome),
        _ => false,
    })
    invariant {
        1 <= index <= outcomes@.len(),
        forall|i: int| #![trigger outcomes@[i]] 1 <= i < index ==>
            effectively_equal(outcomes@[0], outcomes@[i]),
    }
    decreases { outcomes@.len() - index }
    step { index += 1; }
    after {
        let agree = index == outcomes.len();
        verified! {
            if agree {
                assert forall|i: int| #![trigger outcomes@[i]] 0 <= i < outcomes@.len() implies
                    effectively_equal(outcomes@[0], outcomes@[i]) by {}
                lemma_first_decides(outcomes@);
            } else {
                assert(!effectively_equal(outcomes@[0], outcomes@[index as int]));
            }
        }
        agree
    }
}
