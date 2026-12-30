//! The vote binds three fixed-width commitments. The publication head is
//! a separate fence. Authz supplies the eligible, distinct signers after
//! author separation and resolves compound policies and audited bypasses.
use super::StandingVerdict;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn case_frames(input: [u8; 32], producer: [u8; 32], output: [u8; 32], _head: [u8; 32]) -> (parts: Vec<[u8; 32]>);
    ensures { parts@ == seq![input, producer, output], }
    body {
        vec![input, producer, output]
    }
}

verus_fn! {
    /// A vote belongs to the signer under whose key it is written. A
    /// fresh proof must belong to the principal exercising it.
    pub(crate) fn case_principal(actor: u128, owner: u128) -> (same: bool);
    ensures { same == (actor == owner), }
    body { actor == owner }
}

verus_loop_fn! {
    pub(crate) fn admit_case(equal: bool, distinct: usize, needed: usize, answers: &Vec<StandingVerdict>, now: i64, deadline: Option<i64>) -> (ok: bool);
    ensures {
        ok <==> equal && distinct >= needed
            && (deadline matches Some(end) ==> now < end)
            && (forall|i: int| 0 <= i < answers@.len() ==> answers@[i] == StandingVerdict::Current),
    }
    init {
        if !equal || distinct < needed {
            return false;
        }
        if matches!(deadline, Some(end) if now >= end) { return false; }
        let mut at: usize = 0;
    }
    while (at < answers.len())
    invariant {
        at <= answers@.len(),
        forall|i: int| 0 <= i < at ==> answers@[i] == StandingVerdict::Current,
    }
    decreases { answers@.len() - at }
    step {
        if !matches!(answers.get(at), Some(StandingVerdict::Current)) {
            return false;
        }
        at += 1;
    }
    after { true }
}

verus_items! {
    #[derive(Clone, Copy)]
    pub(crate) enum CaseStep {
        Stale,
        Proceed,
        StepUpRequired,
    }
}

verus_fn! {
    /// A receipt needs step-up to replay, independently of the current case.
    /// Only an unanswered attempt can spend a proof on a new write.
    pub(crate) fn case_step(equal: bool, required: bool, keyed_answered: bool) -> (step: CaseStep);
    ensures {
        (step == CaseStep::Stale) <==> !keyed_answered && !equal,
        (step == CaseStep::StepUpRequired) <==> keyed_answered || (equal && required),
        (step == CaseStep::Proceed) <==> !keyed_answered && equal && !required,
    }
    body {
        if keyed_answered {
            CaseStep::StepUpRequired
        } else if !equal {
            CaseStep::Stale
        } else if required {
            CaseStep::StepUpRequired
        } else {
            CaseStep::Proceed
        }
    }
}
