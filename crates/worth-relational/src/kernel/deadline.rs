//! Earliest deadline, optionally restricted to the future of a display sample.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub(crate) fn deadline_meet(prior: Option<i64>, candidate: i64, sample: Option<i64>) -> (next: Option<i64>);
    ensures {
        (sample matches Some(now) && candidate <= now) ==> next == prior,
        (sample matches Some(now) ==> now < candidate) ==> (
            (next matches Some(t) && t <= candidate)
            && (prior matches Some(p) ==> (next matches Some(t) && t <= p))
            && (next == prior || next == Some(candidate))
        ),
    }
    body {
        match sample {
            Some(now) if candidate <= now => prior,
            _ => match prior {
                Some(p) if p < candidate => Some(p),
                _ => Some(candidate),
            },
        }
    }
}

verus_items! {
    /// A memo hit must renew its disclosed output reads. Within that
    /// selection each settled target needs exactly one visit, even on cycles.
    #[derive(Clone, Copy)]
    pub(crate) enum DeadlineSource {
        Memo,
        Settled { visited: bool },
    }
}

verus_fn! {
    pub(crate) fn follow_output(active: bool, source: DeadlineSource) -> (follow: bool);
    ensures {
        follow ==> active,
        source == DeadlineSource::Memo ==> follow == active,
        forall |seen: bool| source == (DeadlineSource::Settled { visited: seen }) ==> follow == (active && !seen),
    }
    body {
        match source {
            DeadlineSource::Memo => active,
            DeadlineSource::Settled { visited } => active && !visited,
        }
    }
}

verus_fn! {
    /// Optional minimum. Absence is the identity on either side.
    pub(crate) fn earliest(left: Option<i64>, right: Option<i64>) -> (end: Option<i64>);
    ensures {
        end == minimum(left, right),
        end == left || end == right,
        left is None ==> end == right,
        right is None ==> end == left,
        left matches Some(a) ==> (end matches Some(t) && t <= a),
        right matches Some(b) ==> (end matches Some(t) && t <= b),
    }
    body {
        match right {
            None => left,
            Some(time) => deadline_meet(left, time, None),
        }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn minimum(a: Option<i64>, b: Option<i64>) -> Option<i64> {
        match (a,b) {
            (Some(x),Some(y)) => if x <= y { a } else { b },
            (None,_) => b,
            (_,None) => a,
        }
    }
    pub(crate) proof fn deadline_associative(a: Option<i64>, b: Option<i64>, c: Option<i64>)
        ensures minimum(minimum(a,b),c) == minimum(a,minimum(b,c)),
    {}
}

verus_fn! {
    /// Inclusive lower bound for the time-ordered fold. An answer line
    /// includes every end, a display only those strictly after its sample.
    pub(crate) fn first_deadline(sample: Option<i64>) -> (start: Option<i64>);
    ensures {
        start is None <==> sample == Some(i64::MAX),
        sample is None ==> start == Some(i64::MIN),
        sample is Some && sample->0 < i64::MAX ==> (start matches Some(t) && t == sample->0 + 1),
    }
    body {
        match sample {
            Some(i64::MAX) => None,
            Some(now) => Some(now + 1),
            None => Some(i64::MIN),
        }
    }
}
