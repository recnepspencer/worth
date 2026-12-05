//! The journal record frame: a self-identifying header, the record's jump
//! pointers to earlier journal records, then the owner payload.
//!
//! The spine of the record at position `p` names, for every `k`, the record at
//! the largest multiple of `2^k` that is at most `p - 1`. Every such record is
//! either the predecessor head or a member of the head's own spine, so a new
//! spine is derived from the head alone, and a lookup descends in O(log n)
//! bounded header reads.
//!
//! When one bundle appends consecutive entries of a journal in one record
//! batch, a later entry names its in-batch predecessors before they have
//! identities: such a spine entry stores the all-zero allocation epoch (never
//! a real identity's) and the predecessor's batch ordinal. Every record of a
//! batch shares one epoch, so decoding resolves the entry against the decoded
//! record's own identity.

use sha2::{Digest, Sha256};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_store_physical_format::{PersistedRecordIdentity, RecordAnchorName};

use super::OrderedJournalName;

const MAGIC: [u8; 8] = *b"WSCJREC1";
const FIXED_HEADER_BYTES: usize = 8 + 32 + 8 + 32 + 8 + 8;
const SPINE_ENTRY_BYTES: usize = 8 + 16 + 8;
/// A position is a `u64`, so a spine names at most 64 distinct records.
const MAXIMUM_SPINE_ENTRIES: usize = 64;
pub(super) const MAXIMUM_HEADER_BYTES: usize =
    FIXED_HEADER_BYTES + MAXIMUM_SPINE_ENTRIES * SPINE_ENTRY_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SpineEntry {
    pub(super) position: u64,
    pub(super) record: SpineRecord,
}

/// The record a spine entry names. Decoded headers name only `Persisted`
/// records; `InBatch` exists only while framing a bundle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SpineRecord {
    Persisted(PersistedRecordIdentity),
    /// The record with this ordinal in the framing record's own batch.
    InBatch(u64),
}

impl SpineEntry {
    /// The named record of a decoded header.
    pub(super) fn persisted(self) -> Option<PersistedRecordIdentity> {
        match self.record {
            SpineRecord::Persisted(record) => Some(record),
            SpineRecord::InBatch(_) => None,
        }
    }
}

/// The decoded header of one journal record.
#[derive(Debug)]
pub(super) struct JournalRecordHeader {
    pub(super) journal: OrderedJournalName,
    pub(super) position: u64,
    pub(super) payload_sha256: CanonicalDigestId,
    pub(super) payload_bytes: u64,
    pub(super) chunk_count: u32,
    /// Strictly descending positions, each below `position`.
    pub(super) spine: Vec<SpineEntry>,
    // Last: the actual spine storage retires before its original reservation.
    _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

impl PartialEq for JournalRecordHeader {
    fn eq(&self, other: &Self) -> bool {
        self.journal == other.journal
            && self.position == other.position
            && self.payload_sha256 == other.payload_sha256
            && self.payload_bytes == other.payload_bytes
            && self.chunk_count == other.chunk_count
            && self.spine == other.spine
    }
}
impl Eq for JournalRecordHeader {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JournalFrameDenial {
    Truncated,
    WrongMagic,
    WrongJournal,
    Malformed,
    #[cfg(test)]
    PayloadDigestMismatch,
}

impl JournalRecordHeader {
    pub(super) fn encoded_bytes(&self) -> usize {
        FIXED_HEADER_BYTES + self.spine.len() * SPINE_ENTRY_BYTES
    }

    /// Encodes the full record: header followed by `payload`.
    pub(super) fn encode_record(&self, payload: &[u8]) -> Vec<u8> {
        let mut bytes = self.encode_header(payload.len());
        bytes.extend_from_slice(payload);
        bytes
    }

    /// This framed header exactly as `decode` reads it back from record
    /// `own`: in-batch spine entries resolve against `own`.
    pub(super) fn decoded_as(&self, own: PersistedRecordIdentity) -> Option<Self> {
        Self::decode(&self.encode_header(0), self.journal, own, None).ok()
    }

    /// The header bytes, with room for `payload_capacity` more.
    fn encode_header(&self, payload_capacity: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.encoded_bytes() + payload_capacity);
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(self.journal.as_str().as_bytes());
        bytes.resize(8 + 32, 0);
        bytes.extend_from_slice(&self.position.to_le_bytes());
        bytes.extend_from_slice(self.payload_sha256.bytes());
        bytes.extend_from_slice(&self.payload_bytes.to_le_bytes());
        bytes.push(self.spine.len() as u8);
        bytes.extend_from_slice(&[0; 3]);
        bytes.extend_from_slice(&self.chunk_count.to_le_bytes());
        for entry in &self.spine {
            bytes.extend_from_slice(&entry.position.to_le_bytes());
            let (epoch, ordinal) = match entry.record {
                SpineRecord::Persisted(record) => (record.allocation_epoch(), record.ordinal()),
                SpineRecord::InBatch(ordinal) => ([0; 16], ordinal),
            };
            bytes.extend_from_slice(&epoch);
            bytes.extend_from_slice(&ordinal.to_le_bytes());
        }
        bytes
    }

    /// Decodes a header from the leading bytes of record `own`. With
    /// `record_bytes` the header must also account for the record's exact
    /// length.
    pub(super) fn decode(
        bytes: &[u8],
        journal: OrderedJournalName,
        own: PersistedRecordIdentity,
        record_bytes: Option<u64>,
    ) -> Result<Self, JournalFrameDenial> {
        Self::decode_reserved(bytes, journal, own, record_bytes, None)
    }

    pub(super) fn decode_funded(
        bytes: &[u8],
        journal: OrderedJournalName,
        own: PersistedRecordIdentity,
        record_bytes: u64,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, super::OrderedJournalReadFailure> {
        let count = bytes
            .get(88)
            .copied()
            .map(usize::from)
            .filter(|count| *count <= MAXIMUM_SPINE_ENTRIES)
            .ok_or(super::OrderedJournalReadFailure::Damaged)?;
        if bytes.len() < FIXED_HEADER_BYTES + count * SPINE_ENTRY_BYTES {
            return Err(super::OrderedJournalReadFailure::Damaged);
        }
        let bytes_needed = (count * std::mem::size_of::<SpineEntry>()) as u64;
        let memory = execution
            .reserve_retained_memory(bytes_needed)
            .map_err(super::OrderedJournalReadFailure::Execution)?;
        Self::decode_reserved(bytes, journal, own, Some(record_bytes), memory)
            .map_err(|_| super::OrderedJournalReadFailure::Damaged)
    }

    fn decode_reserved(
        bytes: &[u8],
        journal: OrderedJournalName,
        own: PersistedRecordIdentity,
        record_bytes: Option<u64>,
        memory: Option<worth_execution::ExecutionMemoryReservation>,
    ) -> Result<Self, JournalFrameDenial> {
        if bytes.len() < FIXED_HEADER_BYTES {
            return Err(JournalFrameDenial::Truncated);
        }
        if bytes[..8] != MAGIC {
            return Err(JournalFrameDenial::WrongMagic);
        }
        let mut name = [0; 32];
        name.copy_from_slice(&bytes[8..40]);
        if RecordAnchorName::new(trimmed(&name)?) != Some(journal.anchor()) {
            return Err(JournalFrameDenial::WrongJournal);
        }
        let position = u64::from_le_bytes(bytes[40..48].try_into().expect("fixed field"));
        let payload_sha256 = bytes[48..80].try_into().expect("fixed field");
        let payload_bytes = u64::from_le_bytes(bytes[80..88].try_into().expect("fixed field"));
        let count = usize::from(bytes[88]);
        let chunk_count = u32::from_le_bytes(bytes[92..96].try_into().expect("fixed field"));
        if position == 0 || count > MAXIMUM_SPINE_ENTRIES || bytes[89..92] != [0; 3] {
            return Err(JournalFrameDenial::Malformed);
        }
        let header_bytes = FIXED_HEADER_BYTES + count * SPINE_ENTRY_BYTES;
        if bytes.len() < header_bytes {
            return Err(JournalFrameDenial::Truncated);
        }
        let stored_bytes = if chunk_count == 0 {
            payload_bytes
        } else {
            if u64::from(chunk_count) > payload_bytes {
                return Err(JournalFrameDenial::Malformed);
            }
            u64::from(chunk_count) * super::chunks::LOCATOR_BYTES as u64
        };
        let total = (header_bytes as u64).checked_add(stored_bytes);
        if total.is_none() || record_bytes.is_some_and(|bytes| total != Some(bytes)) {
            return Err(JournalFrameDenial::Malformed);
        }
        let mut spine = Vec::with_capacity(count);
        for index in 0..count {
            let entry =
                &bytes[FIXED_HEADER_BYTES + index * SPINE_ENTRY_BYTES..][..SPINE_ENTRY_BYTES];
            let entry_position = u64::from_le_bytes(entry[..8].try_into().expect("fixed field"));
            let epoch: [u8; 16] = entry[8..24].try_into().expect("fixed field");
            let ordinal = u64::from_le_bytes(entry[24..32].try_into().expect("fixed field"));
            // An in-batch predecessor is an earlier record of `own`'s batch.
            let record = if epoch == [0; 16] {
                (ordinal < own.ordinal())
                    .then(|| PersistedRecordIdentity::new(own.allocation_epoch(), ordinal))
                    .flatten()
            } else {
                PersistedRecordIdentity::new(epoch, ordinal)
            }
            .ok_or(JournalFrameDenial::Malformed)?;
            let descending = spine
                .last()
                .map_or(entry_position < position, |prior: &SpineEntry| {
                    entry_position < prior.position
                });
            if entry_position == 0 || !descending {
                return Err(JournalFrameDenial::Malformed);
            }
            spine.push(SpineEntry {
                position: entry_position,
                record: SpineRecord::Persisted(record),
            });
        }
        if !spine
            .iter()
            .map(|entry| entry.position)
            .eq(required_positions(position))
        {
            return Err(JournalFrameDenial::Malformed);
        }
        Ok(Self {
            _memory: memory,
            journal,
            position,
            payload_sha256: CanonicalDigestId::new(payload_sha256),
            payload_bytes,
            chunk_count,
            spine,
        })
    }

    /// The header of the record that follows this head at `position + 1`.
    /// `head` names its record durably, or by ordinal when it is framed in
    /// the same batch.
    pub(super) fn successor(
        journal: OrderedJournalName,
        head: Option<(&Self, SpineRecord)>,
        payload: &[u8],
    ) -> Option<Self> {
        let (position, spine) = match head {
            None => (1, Vec::new()),
            Some((head, record)) => {
                let mut candidates = vec![SpineEntry {
                    position: head.position,
                    record,
                }];
                candidates.extend_from_slice(&head.spine);
                let position = head.position.checked_add(1)?;
                (position, required_spine(position, &candidates)?)
            }
        };
        Some(Self {
            _memory: None,
            journal,
            position,
            payload_sha256: CanonicalDigestId::new(Sha256::digest(payload).into()),
            payload_bytes: payload.len() as u64,
            chunk_count: 0,
            spine,
        })
    }

    /// The spine entry to visit next on the way down to `target`: the
    /// smallest-positioned entry at or above it.
    pub(super) fn descend_toward(&self, target: u64) -> Option<SpineEntry> {
        self.spine
            .iter()
            .rev()
            .find(|entry| entry.position >= target)
            .copied()
    }

    #[cfg(test)]
    pub(super) fn verify_payload(&self, payload: &[u8]) -> Result<(), JournalFrameDenial> {
        if payload.len() as u64 != self.payload_bytes
            || <[u8; 32]>::from(Sha256::digest(payload)) != *self.payload_sha256.bytes()
        {
            return Err(JournalFrameDenial::PayloadDigestMismatch);
        }
        Ok(())
    }
}

/// The spine a record at `position` must carry, drawn from `candidates`.
/// `None` when a required earlier record is not among them.
fn required_spine(position: u64, candidates: &[SpineEntry]) -> Option<Vec<SpineEntry>> {
    let mut spine: Vec<SpineEntry> = Vec::new();
    for target in required_positions(position) {
        let entry = candidates.iter().find(|entry| entry.position == target)?;
        spine.push(*entry);
    }
    Some(spine)
}

fn required_positions(position: u64) -> impl Iterator<Item = u64> {
    let below = position.saturating_sub(1);
    let mut previous = None;
    (0..64)
        .map(move |shift| (below >> shift) << shift)
        .take_while(|position| *position != 0)
        .filter(move |position| {
            let distinct = previous != Some(*position);
            previous = Some(*position);
            distinct
        })
}

fn trimmed(name: &[u8; 32]) -> Result<&str, JournalFrameDenial> {
    let end = name
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(name.len());
    if name[end..].iter().any(|byte| *byte != 0) {
        return Err(JournalFrameDenial::WrongJournal);
    }
    std::str::from_utf8(&name[..end]).map_err(|_| JournalFrameDenial::WrongJournal)
}

#[cfg(test)]
#[path = "frame/tests.rs"]
mod tests;
