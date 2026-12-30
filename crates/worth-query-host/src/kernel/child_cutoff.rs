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
