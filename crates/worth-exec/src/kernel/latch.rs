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
    /// A continuation may enter only when neither an earlier checkpoint
    /// nor the current token reports a stop.
    pub(crate) fn checkpoint_stop<S: Copy>(held: Option<S>, observed: Option<S>) -> (stop: Option<S>);
    ensures {
        stop is None <==> held is None && observed is None,
        held is Some ==> stop == held,
        observed is Some ==> stop == latched(held, observed->0),
    }
    body {
        match observed {
            None => held,
            Some(cause) => latch(held, cause).0,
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

verus_fn! {
    /// The first stop of a request that both `exceeded` a ceiling and latched
    /// a stop. A stopped work refuses every later charge at its checkpoint,
    /// so a ceiling it reached came first.
    pub(crate) fn first_stop<S: Copy>(exceeded: Option<S>, stopped: Option<S>) -> (first: Option<S>);
    ensures {
        exceeded is Some ==> first == exceeded,
        exceeded is None ==> first == stopped,
    }
    body {
        match exceeded {
            Some(stop) => Some(stop),
            None => stopped,
        }
    }
}

verus_fn! {
    /// Extend an ordered level. The prefix already includes its longest
    /// child, so a shorter sibling adds nothing to the critical path.
    pub(crate) fn parallel_span(prefix: u64, longest: u64, child: u64) -> (next: (u64, u64));
    ensures {
        next.1 == if child > longest { child } else { longest },
        next.0 == super::ceiling::sum_of(prefix, (next.1 - longest) as u64),
        child <= longest ==> next.0 == prefix,
        longest <= prefix && prefix - longest + next.1 <= u64::MAX ==>
            next.0 == prefix - longest + next.1,
    }
    body {
        let high = if child > longest { child } else { longest };
        (prefix.saturating_add(high - longest), high)
    }
}

verus_fn! {
    /// For either resource, a child may transiently ask for more than it
    /// keeps. Check the exact sum even when the reported peak saturates.
    pub(crate) fn adopt_peak(ceiling: Option<u64>, prior: u64, held: u64, asked: u64) -> (next: (u64, bool));
    ensures {
        next.1 <==> super::ceiling::caps(ceiling, held + asked),
        next.0 >= prior,
        next.0 == if prior >= held + asked { prior } else { super::ceiling::sum_of(held, asked) },
        ceiling is Some && next.1 && prior <= ceiling->0 ==> next.0 <= ceiling->0,
    }
    body {
        let demand = held.saturating_add(asked);
        let peak = if demand > prior { demand } else { prior };
        (peak, super::ceiling::fits_more(ceiling, held, asked))
    }
}
