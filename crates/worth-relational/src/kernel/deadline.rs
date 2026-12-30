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
