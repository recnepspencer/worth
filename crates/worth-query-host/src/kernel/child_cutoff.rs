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
    /// The staging boundary. A child covered by this atomic batch is as
    /// durable as one saved earlier. A failed settlement stages nothing.
    pub(crate) fn stage_answer(answered: bool, children_covered: bool) -> (save: bool);
    ensures {
        save <==> answered && children_covered,
    }
    body {
        answered && children_covered
    }
}
