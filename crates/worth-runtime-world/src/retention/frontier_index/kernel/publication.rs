//! Publication into the index: one frontier, under the nondecreasing latch.

use super::*;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
verus! {
    impl<R> FrontierIndex<R> {
        /// What `epoch` had published, or nothing before its first frontier.
        pub open spec fn published_or_empty(&self, epoch: u64) -> Seq<FrontierEntry<R>> {
            if self.holds_epoch(epoch) { self.published(epoch) } else { Seq::empty() }
        }
    }

    /// The latched time of a frontier observed at `observed` after `entries`.
    pub open spec fn latched<R>(entries: Seq<FrontierEntry<R>>, observed: u64) -> u64 {
        if entries.len() > 0 && entries.last().spec_time() > observed {
            entries.last().spec_time()
        } else {
            observed
        }
    }

    impl<R> FrontierIndex<R> {
        /// Publishing under one epoch leaves every other epoch's frontiers alone.
        pub(super) proof fn lemma_other_epochs_unchanged(
            &self, before: &Self, epoch: u64, changed: int,
        )
            requires
                before.well_formed(),
                self.well_formed(),
                before.epochs@.len() <= self.epochs@.len() <= before.epochs@.len() + 1,
                0 <= changed < self.epochs@.len(),
                self.epochs@[changed].epoch == epoch,
                before.epochs@.len() < self.epochs@.len() ==> changed == before.epochs@.len(),
                forall|e: int| #![trigger self.epochs@[e]]
                    0 <= e < before.epochs@.len() && e != changed ==>
                        self.epochs@[e] == before.epochs@[e],
                changed < before.epochs@.len() ==> before.epochs@[changed].epoch == epoch,
            ensures
                forall|other: u64| other != epoch ==>
                    self.published_or_empty(other) == before.published_or_empty(other),
        {
            assert forall|other: u64| other != epoch implies
                self.published_or_empty(other) == before.published_or_empty(other) by {
                if before.holds_epoch(other) {
                    let e = choose|e: int| #![trigger before.epochs@[e]]
                        0 <= e < before.epochs@.len() && before.epochs@[e].epoch == other;
                    assert(self.epochs@[e] == before.epochs@[e]);
                    before.lemma_published_at(other, e);
                    self.lemma_published_at(other, e);
                } else if self.holds_epoch(other) {
                    let e = choose|e: int| #![trigger self.epochs@[e]]
                        0 <= e < self.epochs@.len() && self.epochs@[e].epoch == other;
                    assert(e != changed);
                    assert(before.epochs@[e].epoch == other);
                    assert(false);
                }
            }
        }
    }

    /// Publishing at the latched time and a newer sequence keeps the order.
    pub proof fn lemma_latched_push_stays_in_order<R>(
        entries: Seq<FrontierEntry<R>>, next: FrontierEntry<R>, observed: u64,
    )
        requires
            published_in_order(entries),
            next.spec_time() == latched(entries, observed),
            forall|i: int| #![trigger entries[i]] 0 <= i < entries.len() ==>
                entries[i].spec_sequence() < next.spec_sequence(),
        ensures
            published_in_order(entries.push(next)),
    {
        let after = entries.push(next);
        assert forall|i: int, j: int| #![trigger after[i], after[j]]
            0 <= i < j < after.len() implies
                after[i].spec_sequence() < after[j].spec_sequence()
                && after[i].spec_time() <= after[j].spec_time() by {
            if j == entries.len() {
                let last = entries.len() - 1;
                assert(after[i] == entries[i]);
                if i < last { assert(entries[i].spec_time() <= entries[last].spec_time()); }
            } else {
                assert(after[i] == entries[i] && after[j] == entries[j]);
            }
        }
    }
}

frontier_fn! {
    /// Publishes the next whole-Home frontier, observed at `observed`.
    ///
    /// Its effective time is `observed`, or the epoch's last effective time when
    /// the clock stepped back. Refuses a sequence not above every published one.
    ///
    /// Complexity: O(epochs), amortized.
    impl FrontierIndex;
    pub fn publish[](
        &mut self, epoch: u64, sequence: u64, observed: u64, root: R
    ) -> (published: Result<(), FrontierOutOfSequence>);
    requires { old(self).well_formed(), }
    ensures {
        final(self).well_formed(),
        match published {
            Ok(()) => final(self).newest_sequence() == Some(sequence)
                && (old(self).newest_sequence() is Some
                    ==> old(self).newest_sequence().unwrap() < sequence)
                && final(self).holds_epoch(epoch)
                && final(self).published(epoch).len()
                    == old(self).published_or_empty(epoch).len() + 1
                && final(self).published(epoch).drop_last()
                    =~= old(self).published_or_empty(epoch)
                && final(self).published(epoch).last().spec_sequence() == sequence
                && final(self).published(epoch).last().spec_root() == root
                && final(self).published(epoch).last().spec_time()
                    == latched(old(self).published_or_empty(epoch), observed)
                && (forall|other: u64| other != epoch ==>
                    final(self).published_or_empty(other)
                        == old(self).published_or_empty(other)),
            Err(_) => *final(self) == *old(self)
                && old(self).newest_sequence() is Some
                && sequence <= old(self).newest_sequence().unwrap(),
        },
    }
    body {
        if let Some(last) = self.last_sequence {
            if sequence <= last {
                return Err(FrontierOutOfSequence);
            }
        }
        let found = self.epoch_position(epoch);
        self.last_sequence = Some(sequence);
        match found {
            Some(position) => {
                verified! { old(self).lemma_published_at(epoch, position as int); }
                let published = self.epochs[position].entries.len();
                let last = self.epochs[position].entries[published - 1].effective_time;
                let effective_time = if last > observed { last } else { observed };
                let entry = FrontierEntry { sequence, effective_time, root };
                verified! {
                    lemma_latched_push_stays_in_order(
                        self.epochs@[position as int].entries@, entry, observed,
                    );
                }
                self.epochs[position].entries.push(entry);
                verified! {
                    assert(self.epochs@.len() == old(self).epochs@.len());
                    assert(self.epochs@[position as int].entries@
                        == old(self).epochs@[position as int].entries@.push(entry));
                    assert(forall|e: int| #![trigger self.epochs@[e]]
                        0 <= e < self.epochs@.len() && e != position ==>
                            self.epochs@[e] == old(self).epochs@[e]);
                    assert(self.well_formed());
                    self.lemma_published_at(epoch, position as int);
                    self.lemma_other_epochs_unchanged(old(self), epoch, position as int);
                    assert(self.published(epoch).drop_last()
                        =~= old(self).published_or_empty(epoch));
                }
            }
            None => {
                let mut entries = Vec::new();
                entries.push(FrontierEntry { sequence, effective_time: observed, root });
                self.epochs.push(EpochFrontiers { epoch, entries });
                verified! {
                    let added = old(self).epochs@.len() as int;
                    assert(self.epochs@[added].epoch == epoch);
                    assert(forall|e: int| #![trigger self.epochs@[e]]
                        0 <= e < added ==> self.epochs@[e] == old(self).epochs@[e]);
                    assert(self.epochs@[added].in_order());
                    assert(self.well_formed());
                    self.lemma_published_at(epoch, added);
                    self.lemma_other_epochs_unchanged(old(self), epoch, added);
                    assert(self.published(epoch).drop_last()
                        =~= old(self).published_or_empty(epoch));
                }
            }
        }
        Ok(())
    }
}
