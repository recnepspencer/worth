//! Compact per-commit write log entry persisted on `CommitNode` pages.
//!
//! `CommitNode.snapshot.rows` already holds every written cell at its `RowKey`;
//! duplicating inline cell payloads inside `CommitNode.writes` doubles page
//! storage on every commit. A `CommitWrite` keeps only the key, phase, restamp
//! and presence flags, plus any held `BlobRef`s for blob reachability.

use worth_value::{
    BlobRef, ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

use super::super::cell::Phase;
use super::super::key::RowKey;
use super::wire::LoggedWrite;
use crate::pages::{Incoming, Outgoing, PageCodec};

const PRESENT: u8 = 1;
const RESTAMPED: u8 = 2;
const HAS_BLOBS: u8 = 4;

/// One branch write as retained on a commit page, without duplicating inline
/// field bytes already stored in `CommitNode.snapshot.rows`.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct CommitWrite {
    pub key: RowKey,
    pub phase: Phase,
    pub restamped: bool,
    pub present: bool,
    pub blobs: Vec<BlobRef>,
}

impl CommitWrite {
    pub fn from_logged(write: &LoggedWrite) -> Self {
        Self {
            key: write.key,
            phase: write.phase,
            restamped: write.restamped,
            present: write.after.is_some(),
            blobs: write.held_blobs().copied().collect(),
        }
    }

    pub fn from_slice(writes: &[LoggedWrite]) -> Vec<Self> {
        writes.iter().map(Self::from_logged).collect()
    }

    pub fn held_blobs(&self) -> impl Iterator<Item = &BlobRef> + '_ {
        self.blobs.iter()
    }
}

impl WorthBinaryValue for CommitWrite {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.commit_write", 1)
            .__derived_field("key", RowKey::FINGERPRINT)
            .__derived_field("phase", u16::FINGERPRINT)
            .__derived_field("flags", u8::FINGERPRINT)
            .__derived_field("blobs", Vec::<BlobRef>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = RowKey::MIN_WIRE_BYTES + 2 + 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.key)?;
        out.write(&self.phase)?;
        let flags = if self.present { PRESENT } else { 0 }
            | if self.restamped { RESTAMPED } else { 0 }
            | if !self.blobs.is_empty() { HAS_BLOBS } else { 0 };
        out.write_tag_u8(flags);
        if !self.blobs.is_empty() {
            out.write(&self.blobs)?;
        }
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let key = input.read()?;
        let phase = input.read()?;
        let flags = input.read_tag_u8()?;
        if flags & !(PRESENT | RESTAMPED | HAS_BLOBS) != 0 {
            return Err(ValueError::OutOfRange {
                what: "commit write flags",
            });
        }
        let blobs = if flags & HAS_BLOBS != 0 {
            let list: Vec<BlobRef> = input.read()?;
            if list.is_empty() {
                return Err(ValueError::NonCanonical {
                    reason: "empty blob list must clear HAS_BLOBS flag",
                });
            }
            list
        } else {
            Vec::new()
        };
        Ok(Self {
            key,
            phase,
            restamped: flags & RESTAMPED != 0,
            present: flags & PRESENT != 0,
            blobs,
        })
    }
}

impl PageCodec for Vec<CommitWrite> {
    type Wire = Vec<CommitWrite>;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Vec<CommitWrite>, crate::Error> {
        Ok(self.clone())
    }

    fn unwire(wire: Vec<CommitWrite>, _: &mut Incoming<'_>) -> Result<Self, crate::Error> {
        Ok(wire)
    }
}
