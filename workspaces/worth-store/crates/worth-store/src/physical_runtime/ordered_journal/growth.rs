//! Request-free tally of the payload bytes each journal committed in this
//! runtime incarnation, observed only when it matches the selected root.
//!
//! Settlement records every entry its publication made durable. A tally covers
//! the contiguous positions `(base, head]`; an entry past `head + 1` restarts it
//! at a strictly larger base, and an entry at or below `head` disables the
//! journal's tally until reopen. An observation is issued only while the tally
//! head equals the selected root's anchor generation, so an entry that became
//! durable without settling here can never be counted as absent. Observations
//! schedule work only and grant no read, coverage or reclamation authority.
use super::{OrderedJournalName, OrderedJournalPublished, OrderedJournalState};
use std::collections::BTreeMap;

/// The exact committed payload bytes of one journal's positions `(base, head]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderedJournalGrowth {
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
        if self.base != earlier.base || self.head < earlier.head {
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
pub(in crate::physical_runtime) struct JournalGrowthTally(BTreeMap<OrderedJournalName, Tally>);

impl JournalGrowthTally {
    pub(in crate::physical_runtime) fn record(
        &mut self,
        journal: OrderedJournalName,
        position: u64,
        payload_bytes: u64,
    ) {
        let restart = position.checked_sub(1).map_or(Tally::Disabled, |base| {
            Tally::Counting(OrderedJournalGrowth {
                base,
                head: position,
                payload_bytes,
            })
        });
        let next = match self.0.get(&journal) {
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
        self.0.insert(journal, next);
    }

    /// A journal with no settled entry is an empty tally based at its head.
    fn observe(&self, journal: OrderedJournalName, head: u64) -> Option<OrderedJournalGrowth> {
        match self.0.get(&journal) {
            None => Some(OrderedJournalGrowth {
                base: head,
                head,
                payload_bytes: 0,
            }),
            Some(Tally::Counting(growth)) if growth.head == head => Some(*growth),
            Some(_) => None,
        }
    }
}

impl OrderedJournalState {
    pub(in crate::physical_runtime) fn observe_growth(
        &self,
        journal: OrderedJournalName,
        head: u64,
    ) -> Option<OrderedJournalGrowth> {
        self.growth.observe(journal, head)
    }

    /// Every entry a publication made durable extends its journal's tally.
    pub(in crate::physical_runtime) fn record_committed(
        &mut self,
        entries: &[(OrderedJournalName, OrderedJournalPublished)],
    ) {
        for (journal, published) in entries {
            if let OrderedJournalPublished::Committed(entry) = published {
                self.growth
                    .record(*journal, entry.position, entry.payload_bytes);
            }
        }
    }
}

#[cfg(test)]
mod tests;
