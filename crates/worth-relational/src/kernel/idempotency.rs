//! The idempotency decisions of keyed runs and effect reconciliation.
//!
//! A keyed run with a receipt is answered from it. Without one, a key
//! issued before the retention watermark may have had its receipt
//! retired, so it is answered as unknown rather than run twice; an
//! unbounded key issues at [`UNBOUNDED`], past every watermark, and is
//! never retired nor answered unknown. The watermark never falls.
//!
//! A provider's report reconciles a sent effect three ways: confirmed
//! completes it, proven not executed returns it to pending so it may be
//! sent again, and still uncertain keeps it uncertain, so an ambiguous
//! answer never dispatches it twice. A settled effect is never moved.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// The issue instant of an unbounded key, in microseconds.
    pub(crate) const UNBOUNDED: i64 = i64::MAX;

    /// What a keyed run does about its key.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum KeyAdmission {
        /// Answer from the receipt.
        Answer,
        /// Its receipt may have been retired: the outcome is unknown.
        Unknown,
        /// Run it, writing its receipt.
        Run,
    }

    /// What a provider reports became of an effect.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum ReconcileOutcome {
        /// It executed.
        Confirmed,
        /// It provably never executed, so it may be sent again.
        ProvenNotExecuted,
        /// The provider cannot tell yet.
        StillUncertain,
    }

    /// How far an effect has got, as reconciliation sees it.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Standing {
        /// Never claimed for sending.
        Pending,
        /// Claimed or accepted: it may have left the home.
        Sent,
        Uncertain,
        Completed,
        Failed,
        Cancelled,
    }

    /// What a report does to an effect.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum Reconciled {
        /// Not yet claimed: no provider can know of it.
        Unclaimed,
        /// The ledger already says so.
        Already,
        /// It contradicts a settled effect.
        Conflicting,
        /// Complete it.
        Complete,
        /// Return it to pending: it may be sent again.
        Resend,
        /// Keep or put it in uncertain.
        Hold,
    }
}

verus_fn! {
    /// Whether a receipt issued at `issued` retires under watermark `mark`.
    pub(crate) fn retires(issued: i64, mark: i64) -> (retired: bool);
    ensures {
        retired <==> issued < mark,
        issued == UNBOUNDED ==> !retired,
    }
    body {
        issued < mark
    }
}

verus_fn! {
    /// The watermark after retiring every receipt issued before `before`:
    /// it rises to `before` and never falls.
    pub(crate) fn raised(mark: Option<i64>, before: i64) -> (next: i64);
    ensures {
        next >= before,
        mark matches Some(old) ==> next >= old,
        next == before || mark == Some(next),
    }
    body {
        match mark {
            Some(old) if old > before => old,
            _ => before,
        }
    }
}

verus_fn! {
    /// What a keyed run issued at `issued` does, holding a `receipt` or not,
    /// under watermark `mark`.
    pub(crate) fn admit_key(receipt: bool, issued: i64, mark: Option<i64>) -> (admission: KeyAdmission);
    ensures {
        receipt <==> admission == KeyAdmission::Answer,
        admission == KeyAdmission::Unknown <==> !receipt && (mark matches Some(m) && issued < m),
        issued == UNBOUNDED ==> admission != KeyAdmission::Unknown,
    }
    body {
        if receipt {
            KeyAdmission::Answer
        } else {
            match mark {
                Some(mark) if retires(issued, mark) => KeyAdmission::Unknown,
                _ => KeyAdmission::Run,
            }
        }
    }
}

verus_fn! {
    /// What `outcome` does to an effect at `standing`.
    pub(crate) fn reconcile(standing: Standing, outcome: ReconcileOutcome) -> (done: Reconciled);
    ensures {
        standing == Standing::Pending <==> done == Reconciled::Unclaimed,
        done == Reconciled::Resend
            <==> outcome == ReconcileOutcome::ProvenNotExecuted
                && (standing == Standing::Sent || standing == Standing::Uncertain),
        done == Reconciled::Complete
            <==> outcome == ReconcileOutcome::Confirmed
                && (standing == Standing::Sent || standing == Standing::Uncertain),
        done == Reconciled::Hold <==> outcome == ReconcileOutcome::StillUncertain && standing == Standing::Sent,
        outcome == ReconcileOutcome::StillUncertain
            ==> done != Reconciled::Resend && done != Reconciled::Complete,
        done == Reconciled::Conflicting
            ==> standing == Standing::Completed || standing == Standing::Failed || standing == Standing::Cancelled,
    }
    body {
        match (standing, outcome) {
            (Standing::Pending, _) => Reconciled::Unclaimed,
            (Standing::Uncertain, ReconcileOutcome::StillUncertain)
            | (Standing::Completed, ReconcileOutcome::Confirmed)
            | (Standing::Completed, ReconcileOutcome::StillUncertain)
            | (Standing::Failed, ReconcileOutcome::ProvenNotExecuted)
            | (Standing::Failed, ReconcileOutcome::StillUncertain)
            | (Standing::Cancelled, ReconcileOutcome::ProvenNotExecuted)
            | (Standing::Cancelled, ReconcileOutcome::StillUncertain) => Reconciled::Already,
            (Standing::Completed, _) | (Standing::Failed, _) | (Standing::Cancelled, _) => {
                Reconciled::Conflicting
            }
            (_, ReconcileOutcome::Confirmed) => Reconciled::Complete,
            (_, ReconcileOutcome::ProvenNotExecuted) => Reconciled::Resend,
            (_, ReconcileOutcome::StillUncertain) => Reconciled::Hold,
        }
    }
}

verus_loop_fn! {
    /// One-based failure count. Even the largest counter needs at most
    /// 64 doublings. Subtract first so the cap comparison cannot wrap.
    pub(crate) fn retry_delay(base:u64,cap:u64,n:u32,hash:u64) -> (delay:u64);
    requires { 0 < base <= cap, }
    ensures {
        0 < delay <= cap,
        delay >= base - base / 2,
        n <= 1 ==> delay == base - base / 2 + (hash as int) % (base / 2 + 1),
        n >= 2 && base >= cap - base ==> delay == cap - cap / 2 + (hash as int) % (cap / 2 + 1),
    }
    init { let mut d=base; let mut i=1u32; }
    while (i < n && i <= 64 && d < cap)
    invariant {
        1 <= i <= 65, base <= d <= cap,
        i == 1 ==> d == base,
        i > 1 && base >= cap - base ==> d == cap,
        n <= 1 ==> i == 1,
    }
    decreases { 65 - i }
    step {
        d = if d >= cap - d { cap } else { d + d };
        i += 1;
    }
    after {
        let half = d / 2;
        d - half + hash % (half + 1)
    }
}

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum WriteDecision {
        Replay,
        Conflict,
        HeadMoved,
        Proceed,
    }
}

verus_fn! {
    /// A receipt answers independently of movement, including the move made
    /// by the lost write itself. Only an unused key needs a current basis.
    pub(crate) fn decide_write(has_receipt: bool, payload_matches: bool, head_matches: bool) -> (d: WriteDecision);
    ensures {
        d == WriteDecision::Replay <==> has_receipt && payload_matches,
        d == WriteDecision::Conflict <==> has_receipt && !payload_matches,
        d == WriteDecision::HeadMoved <==> !has_receipt && !head_matches,
        d == WriteDecision::Proceed <==> !has_receipt && head_matches,
    }
    body {
        if has_receipt {
            if payload_matches { WriteDecision::Replay } else { WriteDecision::Conflict }
        } else if head_matches {
            WriteDecision::Proceed
        } else {
            WriteDecision::HeadMoved
        }
    }
}
