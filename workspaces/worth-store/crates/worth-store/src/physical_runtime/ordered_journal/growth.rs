//! Request-free tally of the payload bytes each journal committed in this
//! runtime incarnation, observed only when it matches the selected root.
//!
//! Settlement records every entry its publication made durable. A tally covers
//! the contiguous positions `(base, head]`; an entry past `head + 1` restarts it
//! at a strictly larger base, and an entry at or below `head` disables the
//! journal's tally until the next acknowledged checkpoint. An observation is issued only while the tally
//! head equals the selected root's anchor generation, so an entry that became
//! durable without settling here can never be counted as absent. Observations
//! schedule work only and grant no read, coverage or reclamation authority.
use super::{OrderedJournalName, OrderedJournalPublished, OrderedJournalState};
use arc_swap::ArcSwap;
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_store_physical_format::RecordAnchorTable;

/// The exact committed payload bytes of one journal's positions `(base, head]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderedJournalGrowth {
    epoch: u64,
    base: u64,
    head: u64,
    payload_bytes: u64,
}

impl OrderedJournalGrowth {
    /// The selected root's head position when this observation was issued.
    pub const fn head(&self) -> u64 {
        self.head
    }

    /// Exact payload bytes of positions `(earlier.head, self.head]`, or `None`
    /// when both observations are not of one contiguous tally.
    pub fn payload_bytes_since(&self, earlier: &Self) -> Option<u64> {
        if self.epoch != earlier.epoch || self.base != earlier.base || self.head < earlier.head {
            return None;
        }
        self.payload_bytes.checked_sub(earlier.payload_bytes)
    }
}

#[derive(Debug, Clone, Copy)]
enum Tally {
    Counting(OrderedJournalGrowth),
    Disabled,
}

#[derive(Debug, Default)]
pub(in crate::physical_runtime) struct JournalGrowthTally(ArcSwap<GrowthSnapshot>);

#[derive(Debug, Clone, Default)]
pub(in crate::physical_runtime) struct GrowthSnapshot {
    epoch: u64,
    journals: BTreeMap<OrderedJournalName, Tally>,
    checkpoint_heads: Arc<RecordAnchorTable>,
}

impl JournalGrowthTally {
    pub(in crate::physical_runtime) fn snapshot(&self) -> arc_swap::Guard<Arc<GrowthSnapshot>> {
        self.0.load()
    }

    /// The journal owner serializes writers; readers take one immutable
    /// snapshot and never contend on the publication mutex.
    fn record_committed(&self, entries: &[(OrderedJournalName, OrderedJournalPublished)]) {
        let mut next = (*self.0.load_full()).clone();
        for (journal, published) in entries {
            if let OrderedJournalPublished::Committed(entry) = published {
                next.record(*journal, entry.position, entry.payload_bytes);
            }
        }
        self.0.store(Arc::new(next));
    }

    pub(in crate::physical_runtime) fn reset(&self, checkpoint_heads: Arc<RecordAnchorTable>) {
        let epoch = self
            .0
            .load()
            .epoch
            .checked_add(1)
            .expect("checkpoint epoch exhausted");
        self.0.store(Arc::new(GrowthSnapshot {
            epoch,
            journals: BTreeMap::new(),
            checkpoint_heads,
        }));
    }
}

impl GrowthSnapshot {
    fn record(&mut self, journal: OrderedJournalName, position: u64, payload_bytes: u64) {
        // A receipt can reach this owner after the checkpoint took its
        // baseline. Its bytes already belong to that baseline.
        if position != 0 && position <= self.checkpoint_heads.generation(journal.anchor()) {
            return;
        }
        let restart = position.checked_sub(1).map_or(Tally::Disabled, |base| {
            Tally::Counting(OrderedJournalGrowth {
                epoch: self.epoch,
                base,
                head: position,
                payload_bytes,
            })
        });
        let next = match self.journals.get(&journal) {
            None => restart,
            Some(Tally::Disabled) => Tally::Disabled,
            Some(Tally::Counting(growth)) if growth.head.checked_add(1) == Some(position) => growth
                .payload_bytes
                .checked_add(payload_bytes)
                .map_or(Tally::Disabled, |payload_bytes| {
                    Tally::Counting(OrderedJournalGrowth {
                        head: position,
                        payload_bytes,
                        ..*growth
                    })
                }),
            Some(Tally::Counting(growth)) if position > growth.head => restart,
            Some(Tally::Counting(_)) => Tally::Disabled,
        };
        self.journals.insert(journal, next);
    }

    /// A journal with no settled entry is an empty tally based at its head.
    fn observe(&self, journal: OrderedJournalName, head: u64) -> Option<OrderedJournalGrowth> {
        match self.journals.get(&journal) {
            None => Some(OrderedJournalGrowth {
                epoch: self.epoch,
                base: head,
                head,
                payload_bytes: 0,
            }),
            Some(Tally::Counting(growth)) if growth.head == head => Some(*growth),
            Some(_) => None,
        }
    }

    pub(in crate::physical_runtime) fn observe_all<const N: usize>(
        &self,
        journals: [OrderedJournalName; N],
        anchors: &RecordAnchorTable,
    ) -> Option<[OrderedJournalGrowth; N]> {
        let mut observed = journals.map(|_| None);
        for (slot, journal) in observed.iter_mut().zip(journals) {
            *slot = Some(self.observe(journal, anchors.generation(journal.anchor()))?);
        }
        Some(observed.map(|growth| growth.expect("every journal was observed")))
    }
}

impl OrderedJournalState {
    pub(in crate::physical_runtime) fn record_committed(
        &mut self,
        entries: &[(OrderedJournalName, OrderedJournalPublished)],
    ) {
        self.growth.record_committed(entries);
    }

    pub(in crate::physical_runtime) fn reset_growth(
        &mut self,
        checkpoint_heads: Arc<RecordAnchorTable>,
    ) {
        self.growth.reset(checkpoint_heads);
    }
}

#[cfg(test)]
mod tests;
