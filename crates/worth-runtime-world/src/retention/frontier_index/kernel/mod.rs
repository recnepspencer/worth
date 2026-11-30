#![allow(unexpected_cfgs)]

//! The whole-Home publication index and its as-of-time resolution.
//!
//! Plain `cargo` compiles these exact bodies without `vstd`, and
//! `tools/verus/run_verus.py check` proves them. Resolution picks the last
//! frontier published at or before the asked time from every frontier ever
//! published, and only then asks whether its root is retained. A pruned answer
//! is refused; no older frontier takes its place.

#[macro_use]
mod macros;
mod publication;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// One published whole-Home frontier.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct FrontierEntry<R> {
        sequence: u64,
        effective_time: u64,
        root: R,
    }

    /// Every frontier published under one comparable time epoch, in order.
    #[derive(Debug, Clone)]
    struct EpochFrontiers<R> {
        epoch: u64,
        entries: Vec<FrontierEntry<R>>,
    }

    /// Every frontier a Home published.
    ///
    /// Sequences strictly increase across the whole index. Within an epoch,
    /// effective time never decreases, whatever the clock reported.
    #[derive(Debug, Clone)]
    pub struct FrontierIndex<R> {
        epochs: Vec<EpochFrontiers<R>>,
        last_sequence: Option<u64>,
    }

    /// A frontier published out of sequence.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct FrontierOutOfSequence;

    /// Why no frontier answers an as-of time.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum AsOfTimeDenial {
        /// The time precedes the epoch's first published frontier.
        NoFrontierBeforeTime,
        /// No frontier was published under the time's epoch.
        IncomparableTimeEpoch,
        /// The answering frontier's root is no longer retained.
        HistoryUnavailable { sequence: u64 },
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    impl<R> FrontierEntry<R> {
        pub closed spec fn spec_sequence(&self) -> u64 { self.sequence }
        pub closed spec fn spec_time(&self) -> u64 { self.effective_time }
        pub closed spec fn spec_root(&self) -> R { self.root }
    }

    /// Sequence strictly increases and effective time never decreases.
    pub open spec fn published_in_order<R>(entries: Seq<FrontierEntry<R>>) -> bool {
        forall|i: int, j: int| #![trigger entries[i], entries[j]]
            0 <= i < j < entries.len() ==>
                entries[i].spec_sequence() < entries[j].spec_sequence()
                && entries[i].spec_time() <= entries[j].spec_time()
    }

    /// `i` is the last of `entries` published at or before `time`.
    pub open spec fn is_as_of<R>(entries: Seq<FrontierEntry<R>>, time: u64, i: int) -> bool {
        0 <= i < entries.len()
        && entries[i].spec_time() <= time
        && forall|j: int| #![trigger entries[j]]
            i < j < entries.len() ==> entries[j].spec_time() > time
    }

    pub open spec fn all_after<R>(entries: Seq<FrontierEntry<R>>, time: u64) -> bool {
        forall|j: int| #![trigger entries[j]]
            0 <= j < entries.len() ==> entries[j].spec_time() > time
    }

    /// The answer keeps every frontier at or before `time` at or before itself:
    /// among equal times it is the highest sequence.
    pub proof fn lemma_as_of_is_prefix_closed<R>(
        entries: Seq<FrontierEntry<R>>, time: u64, i: int, j: int,
    )
        requires
            published_in_order(entries),
            is_as_of(entries, time, i),
            0 <= j < entries.len(),
            entries[j].spec_time() <= time,
        ensures
            j <= i,
            entries[j].spec_sequence() <= entries[i].spec_sequence(),
    {
        if j > i { assert(entries[j].spec_time() > time); }
        if j < i { assert(entries[j].spec_sequence() < entries[i].spec_sequence()); }
    }

    /// A later time never resolves to an earlier frontier.
    pub proof fn lemma_as_of_is_monotone<R>(
        entries: Seq<FrontierEntry<R>>, earlier: u64, later: u64, i: int, j: int,
    )
        requires
            published_in_order(entries),
            earlier <= later,
            is_as_of(entries, earlier, i),
            is_as_of(entries, later, j),
        ensures
            i <= j,
            entries[i].spec_sequence() <= entries[j].spec_sequence(),
    {
        lemma_as_of_is_prefix_closed(entries, later, j, i);
    }

    /// Each time in an epoch has exactly one disposition.
    pub proof fn lemma_as_of_is_unique<R>(
        entries: Seq<FrontierEntry<R>>, time: u64, i: int, j: int,
    )
        requires
            published_in_order(entries),
            is_as_of(entries, time, i),
            is_as_of(entries, time, j),
        ensures
            i == j,
    {
        lemma_as_of_is_prefix_closed(entries, time, i, j);
        lemma_as_of_is_prefix_closed(entries, time, j, i);
    }

    impl<R> EpochFrontiers<R> {
        spec fn in_order(&self) -> bool {
            self.entries@.len() > 0 && published_in_order(self.entries@)
        }
    }

    impl<R> FrontierIndex<R> {
        pub closed spec fn holds_epoch(&self, epoch: u64) -> bool {
            exists|e: int| #![trigger self.epochs@[e]]
                0 <= e < self.epochs@.len() && self.epochs@[e].epoch == epoch
        }

        /// Every frontier ever published under `epoch`.
        pub closed spec fn published(&self, epoch: u64) -> Seq<FrontierEntry<R>>
            recommends self.holds_epoch(epoch)
        {
            let e = choose|e: int| #![trigger self.epochs@[e]]
                0 <= e < self.epochs@.len() && self.epochs@[e].epoch == epoch;
            self.epochs@[e].entries@
        }

        pub closed spec fn newest_sequence(&self) -> Option<u64> { self.last_sequence }

        pub closed spec fn well_formed(&self) -> bool {
            (forall|e: int| #![trigger self.epochs@[e]]
                0 <= e < self.epochs@.len() ==> self.epochs@[e].in_order())
            && (forall|d: int, e: int| #![trigger self.epochs@[d], self.epochs@[e]]
                0 <= d < e < self.epochs@.len()
                    ==> self.epochs@[d].epoch != self.epochs@[e].epoch)
            && (forall|e: int, i: int| #![trigger self.epochs@[e].entries@[i]]
                0 <= e < self.epochs@.len() && 0 <= i < self.epochs@[e].entries@.len()
                    ==> self.last_sequence.is_some()
                        && self.epochs@[e].entries@[i].sequence <= self.last_sequence.unwrap())
        }

        proof fn lemma_published_at(&self, epoch: u64, e: int)
            requires
                self.well_formed(),
                0 <= e < self.epochs@.len(),
                self.epochs@[e].epoch == epoch,
            ensures
                self.holds_epoch(epoch),
                self.published(epoch) == self.epochs@[e].entries@,
                published_in_order(self.published(epoch)),
        {
            let d = choose|d: int| #![trigger self.epochs@[d]]
                0 <= d < self.epochs@.len() && self.epochs@[d].epoch == epoch;
            assert(0 <= d < self.epochs@.len() && self.epochs@[d].epoch == epoch);
            if d < e { assert(self.epochs@[d].epoch != self.epochs@[e].epoch); }
            if e < d { assert(self.epochs@[e].epoch != self.epochs@[d].epoch); }
            assert(self.epochs@[e].in_order());
        }
    }
}

frontier_fn! {
    impl FrontierEntry;
    pub fn sequence[](&self) -> (sequence: u64);
    ensures { sequence == self.spec_sequence(), }
    body { self.sequence }
}

frontier_fn! {
    /// The World's latched time of publication, in Unix nanoseconds.
    impl FrontierEntry;
    pub fn effective_time[](&self) -> (time: u64);
    ensures { time == self.spec_time(), }
    body { self.effective_time }
}

frontier_fn! {
    impl FrontierEntry;
    pub fn root[](&self) -> (root: &R);
    ensures { *root == self.spec_root(), }
    body { &self.root }
}

frontier_loop_fn! {
    /// How many entries were published at or before `time`.
    impl EpochFrontiers;
    fn published_through(&self, time: u64) -> (count: usize);
    requires { self.in_order(), }
    ensures {
        count <= self.entries@.len(),
        forall|i: int| #![trigger self.entries@[i]]
            0 <= i < count ==> self.entries@[i].effective_time <= time,
        forall|i: int| #![trigger self.entries@[i]]
            count <= i < self.entries@.len() ==> self.entries@[i].effective_time > time,
    }
    init {
        let mut low: usize = 0;
        let mut high: usize = self.entries.len();
    }
    while (low < high)
    invariant {
        self.in_order(),
        low <= high <= self.entries@.len(),
        forall|i: int| #![trigger self.entries@[i]]
            0 <= i < low ==> self.entries@[i].effective_time <= time,
        forall|i: int| #![trigger self.entries@[i]]
            high <= i < self.entries@.len() ==> self.entries@[i].effective_time > time,
    }
    decreases { high - low, }
    step {
        let middle = low + (high - low) / 2;
        if self.entries[middle].effective_time <= time {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    after { low }
}

frontier_loop_fn! {
    impl FrontierIndex;
    fn epoch_position(&self, epoch: u64) -> (found: Option<usize>);
    ensures {
        match found {
            Some(e) => e < self.epochs@.len() && self.epochs@[e as int].epoch == epoch,
            None => !self.holds_epoch(epoch),
        },
    }
    init { let mut e: usize = 0; }
    while (e < self.epochs.len())
    invariant {
        e <= self.epochs@.len(),
        forall|d: int| #![trigger self.epochs@[d]] 0 <= d < e ==> self.epochs@[d].epoch != epoch,
    }
    decreases { self.epochs@.len() - e, }
    step {
        if self.epochs[e].epoch == epoch {
            return Some(e);
        }
        e += 1;
    }
    after { None }
}

frontier_fn! {
    /// An index that has published nothing.
    impl FrontierIndex;
    pub fn empty[]() -> (index: Self);
    ensures { index.well_formed(), index.newest_sequence() is None, }
    body {
        Self { epochs: Vec::new(), last_sequence: None }
    }
}

frontier_fn! {
    /// The frontier published last at or before `time` in `epoch`.
    ///
    /// The whole index is searched before `retained` is asked about the one
    /// frontier found, so pruning can only refuse an answer, never change it.
    ///
    /// Complexity: O(epochs + log frontiers).
    impl FrontierIndex;
    pub fn resolve_at_time[<F: Fn(&FrontierEntry<R>) -> bool>](
        &self, epoch: u64, time: u64, retained: F
    ) -> (resolved: Result<&FrontierEntry<R>, AsOfTimeDenial>);
    requires {
        self.well_formed(),
        forall|entry: &FrontierEntry<R>| retained.requires((entry,)),
    }
    ensures {
        match resolved {
            Ok(entry) => self.holds_epoch(epoch)
                && published_in_order(self.published(epoch))
                && (exists|i: int| is_as_of(self.published(epoch), time, i)
                    && #[trigger] self.published(epoch)[i] == *entry)
                && retained.ensures((entry,), true),
            Err(AsOfTimeDenial::HistoryUnavailable { sequence }) => self.holds_epoch(epoch)
                && (exists|i: int| is_as_of(self.published(epoch), time, i)
                    && #[trigger] self.published(epoch)[i].spec_sequence() == sequence
                    && retained.ensures((&self.published(epoch)[i],), false)),
            Err(AsOfTimeDenial::NoFrontierBeforeTime) =>
                self.holds_epoch(epoch) && all_after(self.published(epoch), time),
            Err(AsOfTimeDenial::IncomparableTimeEpoch) => !self.holds_epoch(epoch),
        },
    }
    body {
        let Some(position) = self.epoch_position(epoch) else {
            return Err(AsOfTimeDenial::IncomparableTimeEpoch);
        };
        let frontiers = &self.epochs[position];
        verified! { self.lemma_published_at(epoch, position as int); }
        let published = frontiers.published_through(time);
        if published == 0 {
            return Err(AsOfTimeDenial::NoFrontierBeforeTime);
        }
        let entry = &frontiers.entries[published - 1];
        verified! { assert(is_as_of(self.published(epoch), time, published - 1)); }
        if retained(entry) {
            Ok(entry)
        } else {
            Err(AsOfTimeDenial::HistoryUnavailable { sequence: entry.sequence })
        }
    }
}
