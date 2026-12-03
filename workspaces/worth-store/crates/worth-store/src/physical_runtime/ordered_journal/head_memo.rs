//! The header of each journal's newest committed entry, kept as the entry's
//! record decodes it, so the next bundle frames its successor without reading
//! the head record back.
//!
//! An entry is keyed by the head's persisted record identity. Identities are
//! never reused and a persisted record never changes, so an entry whose
//! identity is the selected root's head anchor record holds exactly the
//! header `read_header` would decode from it. Any other head reads its
//! record. Taking an entry removes it; a completed bundle replaces it. The
//! memo is runtime memory only: reopen starts empty. Modeled in
//! `specs/lean/journal_head_memo`.
use std::collections::BTreeMap;

use worth_store_physical_format::PersistedRecordIdentity;

use super::frame::JournalRecordHeader;
use super::{OrderedJournalName, OrderedJournalState};

/// The last entry one bundle framed for a journal: its index among the
/// bundle's records and the header it framed.
pub(in crate::physical_runtime::ordered_journal) struct FramedHead {
    pub(in crate::physical_runtime::ordered_journal) journal: OrderedJournalName,
    pub(in crate::physical_runtime::ordered_journal) record_index: usize,
    pub(in crate::physical_runtime::ordered_journal) header: JournalRecordHeader,
}

#[derive(Default)]
pub(super) struct JournalHeadMemo(
    BTreeMap<OrderedJournalName, (PersistedRecordIdentity, JournalRecordHeader)>,
);

impl JournalHeadMemo {
    fn remember(
        &mut self,
        journal: OrderedJournalName,
        record: PersistedRecordIdentity,
        header: Option<JournalRecordHeader>,
    ) {
        match header {
            Some(header) => {
                self.0.insert(journal, (record, header));
            }
            None => {
                self.0.remove(&journal);
            }
        }
    }

    fn take(
        &mut self,
        journal: OrderedJournalName,
        record: PersistedRecordIdentity,
    ) -> Option<JournalRecordHeader> {
        let (held, _) = self.0.get(&journal)?;
        if *held != record {
            return None;
        }
        self.0.remove(&journal).map(|(_, header)| header)
    }
}

impl OrderedJournalState {
    /// Remembers the head each journal of a completed bundle committed;
    /// `records` are the bundle's persisted records in framing order.
    pub(in crate::physical_runtime::ordered_journal) fn remember_heads(
        &mut self,
        heads: Vec<FramedHead>,
        records: &[PersistedRecordIdentity],
    ) {
        for head in heads {
            let Some(&record) = records.get(head.record_index) else {
                self.heads.0.remove(&head.journal);
                continue;
            };
            let decoded = head.header.decoded_as(record);
            self.heads.remember(head.journal, record, decoded);
        }
    }

    /// The remembered header of `journal`'s head when that head is `record`.
    pub(in crate::physical_runtime::ordered_journal) fn take_head_header(
        &mut self,
        journal: OrderedJournalName,
        record: PersistedRecordIdentity,
    ) -> Option<JournalRecordHeader> {
        self.heads.take(journal, record)
    }
}

#[cfg(test)]
#[path = "head_memo/tests.rs"]
mod tests;
