//! The one successor algorithm of a journal: read the protected head, admit
//! the requested position and frame its record. Single publications and
//! bundles both plan each journal entry here, under the Home journal writer.
use super::super::lookup::read_header;
use super::super::*;
use worth_store_ordered_journal::facade::{JournalRecordHeader, SpineRecord};
use worth_store_physical_format::RecordAnchor;

type Failure = OrderedJournalPublicationFailure;

/// What one journal says about a requested entry.
pub(in crate::physical_runtime::ordered_journal) enum JournalSuccessor {
    /// The position is the head plus one: append `record`, advancing the
    /// journal anchor from `expected_generation` (zero for a new journal).
    Next {
        record: Vec<u8>,
        expected_generation: u64,
        /// The framed header, for a later in-batch entry of this journal.
        header: JournalRecordHeader,
    },
    /// The identical entry is already durable.
    AlreadyCommitted(OrderedJournalEntry),
}

pub(in crate::physical_runtime::ordered_journal) struct PlannedJournalSuccessor {
    pub(in crate::physical_runtime::ordered_journal) successor: JournalSuccessor,
    /// Anchors the selected root holds, for the anchor table bound.
    pub(in crate::physical_runtime::ordered_journal) selected_anchors: usize,
}

impl OrderedJournal<'_> {
    /// Plans `payload` (digest `digest`) at `position`. Refusals have no
    /// effect: a gap, a different durable payload, or damage.
    pub(in crate::physical_runtime::ordered_journal) fn plan_successor(
        &self,
        position: u64,
        payload: &[u8],
        digest: [u8; 32],
        chunked: Option<chunks::ChunkedPayload>,
    ) -> Result<PlannedJournalSuccessor, Failure> {
        let reader = self.reader().map_err(Failure::Read)?;
        let selected_anchors = reader.selected_record_anchors().iter().count();
        let head = self.head_anchor(&reader);
        let head_position = head.map_or(0, RecordAnchor::generation);
        if position >= 1 && position <= head_position {
            let entry = self.locate(&reader, position).map_err(Failure::Read)?;
            return if entry.payload_sha256() == digest {
                Ok(PlannedJournalSuccessor {
                    successor: JournalSuccessor::AlreadyCommitted(entry),
                    selected_anchors,
                })
            } else {
                Err(Failure::PositionConflict(entry))
            };
        }
        if Some(position) != head_position.checked_add(1) {
            return Err(Failure::PositionGap {
                head: head_position,
                requested: position,
            });
        }
        let head_header = match head {
            Some(anchor) => {
                let remembered = self
                    .runtime
                    .ordered_journal_state()
                    .heads
                    .take_head_header(self.name, anchor.record());
                let header = match remembered {
                    Some(header) => header,
                    None => read_header(&reader, self, anchor.record()).map_err(Failure::Read)?,
                };
                Some((header, anchor.record()))
            }
            None => None,
        };
        drop(reader);
        let mut header = JournalRecordHeader::successor(
            self.name,
            head_header
                .as_ref()
                .map(|(header, record)| (header, SpineRecord::Persisted(*record))),
            payload,
        )
        .filter(|header| header.position == position)
        .ok_or(Failure::Read(OrderedJournalReadFailure::Damaged))?;
        set_chunked_payload(&mut header, chunked);
        Ok(PlannedJournalSuccessor {
            successor: JournalSuccessor::Next {
                record: header.encode_record(payload),
                expected_generation: head_position,
                header,
            },
            selected_anchors,
        })
    }

    /// Frames `payload` at `predecessor.position + 1` after a predecessor
    /// framed earlier in the same batch with batch ordinal `ordinal`.
    pub(in crate::physical_runtime::ordered_journal) fn frame_in_batch_successor(
        &self,
        predecessor: &JournalRecordHeader,
        ordinal: u64,
        payload: &[u8],
        chunked: Option<chunks::ChunkedPayload>,
    ) -> Result<(JournalRecordHeader, Vec<u8>), Failure> {
        let mut header = JournalRecordHeader::successor(
            self.name,
            Some((predecessor, SpineRecord::InBatch(ordinal))),
            payload,
        )
        .ok_or(Failure::Read(OrderedJournalReadFailure::Damaged))?;
        set_chunked_payload(&mut header, chunked);
        let record = header.encode_record(payload);
        Ok((header, record))
    }
}

fn set_chunked_payload(header: &mut JournalRecordHeader, chunked: Option<chunks::ChunkedPayload>) {
    if let Some(chunked) = chunked {
        header.chunk_count = chunked.count;
        header.payload_bytes = chunked.payload_bytes;
        header.payload_sha256 =
            worth_foundational_identities::facade::CanonicalDigestId::new(chunked.digest);
    }
}
