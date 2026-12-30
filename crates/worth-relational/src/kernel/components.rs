//! Decisions shared by incidence maintenance and final partition repair.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy, Eq, PartialEq)]
    pub(crate) enum EdgePhase { Remove, Add }

    #[derive(Clone, Copy, Eq, PartialEq)]
    pub(crate) enum PartitionChange { Preserve, Join, Split }
}

// A row replacement has one identity even if its two ends have changed.
// Detach every old incidence before installing any new image.
verus_fn! {
    pub(crate) fn edge_phases() -> (order: [EdgePhase; 2]);
    ensures {
        order[0] == EdgePhase::Remove,
        order[1] == EdgePhase::Add,
    }
    body {
        [EdgePhase::Remove, EdgePhase::Add]
    }
}

// The posting follows the authored reference even while its target is
// absent. Only a live target has an owner to validate in this head.
verus_fn! {
    pub(crate) fn link_endpoint<T: Copy>(authored: Option<T>, present: bool) -> (ends: (Option<T>, Option<T>));
    ensures {
        ends.0 == authored,
        ends.1 == (if present { authored } else { None }),
    }
    body {
        (authored, if present { authored } else { None })
    }
}

// Components::pair tests both ends against the live mobile set. Neither
// a retained posting nor a prescribed member is evidence of mobility.
verus_fn! {
    pub(crate) fn conducts(active: bool, from_mobile: bool, to_mobile: bool) -> (pass: bool);
    ensures {
        pass ==> from_mobile && to_mobile && active,
        active && from_mobile && to_mobile ==> pass,
    }
    body {
        active && from_mobile && to_mobile
    }
}

// Compare equivalence before and after the *whole* batch. A cut whose
// ends are still connected cannot retire a component, even in a cycle.
verus_fn! {
    pub(crate) fn partition_change(together_before: bool, together_after: bool) -> (change: PartitionChange);
    ensures {
        (change == PartitionChange::Join) <==> !together_before && together_after,
        (change == PartitionChange::Split) <==> together_before && !together_after,
        (change == PartitionChange::Preserve) <==> together_before == together_after,
    }
    body {
        if together_before == together_after { PartitionChange::Preserve }
        else if together_after { PartitionChange::Join }
        else { PartitionChange::Split }
    }
}

// EntityId's derived Ord compares table, slot and generation in that order.
verus_items! {
    type Key = (u32, u64, u32);
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn le(a: Key, b: Key) -> bool {
        a.0 < b.0 || (a.0 == b.0 && (a.1 < b.1 || (a.1 == b.1 && a.2 <= b.2)))
    }
}

verus_fn! {
    pub(crate) fn prefer_member(candidate: Key, least: Key) -> (replace: bool);
    ensures {
        replace ==> le(candidate, least) && candidate != least,
        !replace ==> le(least, candidate),
    }
    body {
        if candidate.0 != least.0 { candidate.0 < least.0 }
        else if candidate.1 != least.1 { candidate.1 < least.1 }
        else { candidate.2 < least.2 }
    }
}

verus_fn! {
    pub(crate) fn write_label(past: Option<Key>, next: Option<Key>) -> (write: bool);
    ensures {
        write <==> past != next,
    }
    body {
        match (past, next) {
            (Some(a), Some(b)) => prefer_member(a, b) || prefer_member(b, a),
            (None, None) => false,
            _ => true,
        }
    }
}
