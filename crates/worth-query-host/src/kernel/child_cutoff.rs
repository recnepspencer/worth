//! One step of ordered validation. The host supplies the result of its
//! disclosure fence (including the clock), never an answer in lieu of it.
//! An absent child needs settlement even if its old digest is available.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Cut {
        Abort,
        Run,
        Settle,
        Next,
        Rebuild,
        Release,
    }

    pub(crate) enum Retention {
        Discard,
        Local,
        Covered,
    }
}

verus_fn! {
    /// Only a settled, authorized, equal child advances the cursor. At
    /// exhaustion release needs a fresh closure checked by the host.
    pub(crate) fn child_cutoff(authorized: bool, stopped: bool, remaining: bool, settled: bool,
                              equal: bool, rebuilt: bool) -> (step: Cut);
    ensures {
        step == Cut::Abort <==> stopped || !authorized,
        step == Cut::Settle <==> !stopped && authorized && remaining && !settled,
        step == Cut::Next <==> !stopped && authorized && remaining && settled && equal,
        step == Cut::Run <==> !stopped && authorized && remaining && settled && !equal,
        step == Cut::Rebuild <==> !stopped && authorized && !remaining && !rebuilt,
        step == Cut::Release <==> !stopped && authorized && !remaining && rebuilt,
    }
    body {
        if stopped || !authorized {
            Cut::Abort
        } else if !remaining {
            if rebuilt { Cut::Release } else { Cut::Rebuild }
        } else if !settled {
            Cut::Settle
        } else if equal {
            Cut::Next
        } else {
            Cut::Run
        }
    }
}

verus_fn! {
    /// Every released answer can be recalled inside this settlement.
    /// Only a covered answer may also be staged for other settlements.
    /// Coverage includes children saved earlier or in the same batch.
    pub(crate) fn retain_answer(step: Cut, covered: bool) -> (keep: Retention);
    ensures {
        keep != Retention::Discard <==> step == Cut::Release,
        keep == Retention::Local <==> step == Cut::Release && !covered,
        keep == Retention::Covered <==> step == Cut::Release && covered,
    }
    body {
        if !matches!(step, Cut::Release) {
            Retention::Discard
        } else if covered {
            Retention::Covered
        } else {
            Retention::Local
        }
    }
}

verus_fn! {
    /// Evidence depending on the current head is useful inside a private
    /// history walk with that head fixed. It cannot certify a reusable memo.
    /// Neither kind of validation can repair missing observations.
    pub(crate) fn covers_answer(complete: bool, local: bool, head_dependent: bool, history: bool) -> (covers: bool);
    ensures {
        covers ==> complete && !local,
        covers && head_dependent ==> history,
        complete && !local && (!head_dependent || history) ==> covers,
    }
    body {
        complete && !local && (history || !head_dependent)
    }
}

verus_fn! {
    /// Recheck the request after a flight wakes. A flight carries the
    /// value but not the publication that pays the request's work debt.
    pub(crate) fn accept_flight(local: bool, owes: bool, same_head: bool) -> (accept: bool);
    ensures {
        accept <==> !local && !owes && same_head,
    }
    body {
        !local && !owes && same_head
    }
}

verus_fn! {
    /// A single cost record cannot settle the separate publications
    /// of a descendant, even if the caller handled its refusal.
    pub(crate) fn replayable_leaf(covered: bool, nested: bool) -> (replay: bool);
    ensures {
        replay <==> covered && !nested,
    }
    body {
        covered && !nested
    }
}
