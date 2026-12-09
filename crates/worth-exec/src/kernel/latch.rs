//! The stop latch: the first request stop a piece of work observes is the
//! one it answers from then on. Latching never unlatches and never replaces
//! the first stop, and a settled piece that observed no stop leaves the
//! latch, and its own answer, alone.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
verus! {
    /// The latch after observing `stop`: the first stop stays.
    pub(crate) open spec fn latched<S>(held: Option<S>, stop: S) -> Option<S> {
        match held {
            Some(first) => Some(first),
            None => Some(stop),
        }
    }

    /// The latch after observing every stop of `stops`, in order.
    pub(crate) open spec fn latched_all<S>(held: Option<S>, stops: Seq<S>) -> Option<S>
        decreases stops.len(),
    {
        if stops.len() == 0 { held } else { latched_all(latched(held, stops[0]), stops.drop_first()) }
    }

    /// However many stops follow, a latch holds its first stop: once
    /// latched, no transition unlatches it or replaces its stop.
    pub(crate) proof fn lemma_first_stop_stays<S>(held: Option<S>, stops: Seq<S>)
        ensures
            held is Some ==> latched_all(held, stops) == held,
            held is None && stops.len() > 0 ==> latched_all(held, stops) == Some(stops[0]),
            held is None && stops.len() == 0 ==> latched_all(held, stops) is None,
        decreases stops.len(),
    {
        if stops.len() > 0 {
            lemma_first_stop_stays(latched(held, stops[0]), stops.drop_first());
        }
    }
}

verus_fn! {
    /// Latches `stop` unless an earlier stop is held: the new latch and the
    /// stop the work now answers.
    pub(crate) fn latch<S: Copy>(held: Option<S>, stop: S) -> (next: (Option<S>, S));
    ensures {
        next.0 == latched(held, stop),
        next.0 == Some(next.1),
        held is Some ==> next.1 == held->0,
    }
    body {
        match held {
            Some(first) => (Some(first), first),
            None => (Some(stop), stop),
        }
    }
}

verus_fn! {
    /// Settles the stop a finished piece `observed`, if any: the new latch,
    /// and the stop that replaces the piece's answer. A piece that observed
    /// none keeps its answer and leaves the latch as it was.
    pub(crate) fn settle_stop<S: Copy>(held: Option<S>, observed: Option<S>) -> (next: (Option<S>, Option<S>));
    ensures {
        observed is None ==> next.0 == held && next.1 is None,
        observed is Some ==> next.0 == latched(held, observed->0) && next.1 == next.0,
        held is Some ==> next.0 == held,
    }
    body {
        match observed {
            Some(stop) => {
                let (held, first) = latch(held, stop);
                (held, Some(first))
            }
            None => (held, None),
        }
    }
}
