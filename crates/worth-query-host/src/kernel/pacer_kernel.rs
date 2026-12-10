//! When a watch evaluates, and whether what it evaluated may be delivered.
//!
//! A watch's temporal policy (debounce, throttle) may hold a change back,
//! but never a change of the principal's authority: the first poll, a
//! retry of a page refused for a posture move, and a posture move each
//! evaluate at once, whatever the policy holds. A page is delivered only
//! if the posture it was evaluated under still stands when it is
//! delivered; otherwise it is never served and the watch evaluates again.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// How one poll proceeds.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum PollPlan {
        /// Evaluate now, bypassing the policy.
        Now,
        /// Let the policy pace it, bumping its input when `changed`.
        Paced { changed: bool },
    }

    /// What becomes of a page once evaluated.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum PageAdmission {
        /// Deliver it.
        Deliver,
        /// It equals the page last delivered.
        Suppress,
        /// The posture moved while it was evaluated: discard it and evaluate
        /// again at once.
        Reevaluate,
    }
}

verus_fn! {
    /// The plan of a poll that is the watch's `first`, retries a page
    /// discarded by `retry`, saw what the principal observes `changed`, and
    /// saw its posture move. A fresh watch or a moved posture is never held
    /// back by the policy.
    pub(crate) fn plan_poll(first: bool, retry: bool, changed: bool, posture_moved: bool) -> (plan: PollPlan);
    ensures {
        plan == PollPlan::Now <==> first || retry || posture_moved,
        plan matches PollPlan::Paced { changed: bump } ==> bump == changed,
    }
    body {
        if first || retry || posture_moved {
            PollPlan::Now
        } else {
            PollPlan::Paced { changed }
        }
    }
}

verus_fn! {
    /// Whether a page evaluated under a posture that still `held` when it
    /// finished, and that `repeats` the page last delivered, is delivered.
    /// No page evaluated under a posture since moved is ever delivered.
    pub(crate) fn admit_page(held: bool, repeats: bool) -> (admission: PageAdmission);
    ensures {
        admission == PageAdmission::Deliver <==> held && !repeats,
        !held <==> admission == PageAdmission::Reevaluate,
    }
    body {
        if !held {
            PageAdmission::Reevaluate
        } else if repeats {
            PageAdmission::Suppress
        } else {
            PageAdmission::Deliver
        }
    }
}
