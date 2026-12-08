#![allow(unexpected_cfgs)]

//! The revision compare-and-set every review transition passes.
//!
//! Plain `cargo` compiles these exact bodies without `vstd`, and
//! `tools/verus/run_verus.py check` proves them: a transition is admitted only
//! at the revision it was decided against and from a phase it may leave, each
//! admitted record moves the revision forward by exactly one, and a settled or
//! cancelled review never moves again.

#[macro_use]
mod macros;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum HomeReviewPhase {
        /// Conflicts remain to resolve.
        Open,
        /// Every conflict is resolved and the draft is fixed.
        Sealed,
        /// Submitted for approval.
        Proposed,
        /// An approval began to settle it; its fate is the target's to tell.
        Settling,
        Settled,
        Cancelled,
    }

    /// Why a review refused a transition.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum ReviewStepRefusal {
        /// Another transition recorded first.
        RevisionMoved { current: u64 },
        /// The review's phase does not allow it.
        Phase(HomeReviewPhase),
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// A review no transition moves again.
    pub open spec fn terminal(phase: HomeReviewPhase) -> bool {
        phase == HomeReviewPhase::Settled || phase == HomeReviewPhase::Cancelled
    }
}

kernel_fn! {
    fn same_phase(left: HomeReviewPhase, right: HomeReviewPhase) -> (same: bool);
    ensures { same <==> left == right, }
    body {
        matches!(
            (left, right),
            (HomeReviewPhase::Open, HomeReviewPhase::Open)
                | (HomeReviewPhase::Sealed, HomeReviewPhase::Sealed)
                | (HomeReviewPhase::Proposed, HomeReviewPhase::Proposed)
                | (HomeReviewPhase::Settling, HomeReviewPhase::Settling)
                | (HomeReviewPhase::Settled, HomeReviewPhase::Settled)
                | (HomeReviewPhase::Cancelled, HomeReviewPhase::Cancelled)
        )
    }
}

kernel_loop_fn! {
    /// Admit a transition decided at `expected` on a review now at `current` in
    /// `phase`, which must be among the phases the transition may leave. A moved
    /// revision is reported first, and a settled or cancelled review admits none.
    pub fn admit_at(current: u64, expected: u64, phase: HomeReviewPhase, leaves: &[HomeReviewPhase])
        -> (admitted: Result<(), ReviewStepRefusal>);
    ensures {
        admitted.is_ok() <==> current == expected && !terminal(phase) && leaves@.contains(phase),
        current != expected ==> admitted == Err::<(), ReviewStepRefusal>(
            ReviewStepRefusal::RevisionMoved { current }),
    }
    init {
        if current != expected {
            return Err(ReviewStepRefusal::RevisionMoved { current });
        }
        if matches!(phase, HomeReviewPhase::Settled | HomeReviewPhase::Cancelled) {
            return Err(ReviewStepRefusal::Phase(phase));
        }
        let mut index: usize = 0;
    }
    while (index < leaves.len() && !same_phase(leaves[index], phase))
    invariant {
        index <= leaves@.len(),
        forall|i: int| 0 <= i < index ==> leaves@[i] != phase,
    }
    decreases { leaves@.len() - index }
    step { index += 1; }
    after {
        if index < leaves.len() {
            verified! { assert(leaves@[index as int] == phase); }
            Ok(())
        } else {
            Err(ReviewStepRefusal::Phase(phase))
        }
    }
}

kernel_fn! {
    /// The revision and phase after one admitted record. `next` is the phase it
    /// enters, or `None` to stay. `None` answers a terminal review, which no
    /// record moves, or an exhausted revision.
    pub fn advance_cas(revision: u64, phase: HomeReviewPhase, next: Option<HomeReviewPhase>)
        -> (advanced: Option<(u64, HomeReviewPhase)>);
    ensures {
        advanced.is_some() <==> !terminal(phase) && revision < u64::MAX,
        advanced matches Some((after, entered)) ==> after == revision + 1
            && entered == (match next { Some(n) => n, None => phase }),
    }
    body {
        if matches!(phase, HomeReviewPhase::Settled | HomeReviewPhase::Cancelled) {
            return None;
        }
        let after = revision.checked_add(1)?;
        let entered = match next {
            Some(next) => next,
            None => phase,
        };
        Some((after, entered))
    }
}
