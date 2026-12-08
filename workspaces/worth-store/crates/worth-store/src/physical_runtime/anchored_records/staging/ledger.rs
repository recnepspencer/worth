//! The staging ledger's selected frame and authenticated predecessor chain.
//! Every append writes one bounded table. Only finalization and abandoned
//! session cleanup walk the chain under a protected root.

use std::collections::BTreeSet;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use worth_store_physical_format::PersistedRecordIdentity;

use super::super::frame::AnchoredRecordHeader;
use super::super::membership::{SelectedRecord, ValueMembership};
use super::super::verified_value::{read_verified_selected, PayloadRetention};
use super::super::{
    AnchoredRecordDamage, AnchoredRecordMemberLocator, AnchoredRecordName,
    AnchoredRecordPublicationFailure, AnchoredRecordReadFailure, AnchoredRecords,
    MAXIMUM_ANCHORED_RECORD_MEMBERS,
};
use super::member::StagingToken;
use crate::physical_runtime::{PhysicalRecordId, PhysicalRecordReader, RuntimeIdentity};

/// The ledger's anchor name. Reserved: only the staging door publishes it.
const LEDGER_NAME: &str = "store.anchored-staging";

/// The payload of a ledger no session owns.
pub(super) const EMPTY_LEDGER_PAYLOAD: &[u8] = b"worth.store.anchored-staging.empty.v1";
pub(super) const MAXIMUM_STAGED_CHUNKS: usize = MAXIMUM_ANCHORED_RECORD_MEMBERS / 2;
pub(super) const MAXIMUM_STAGE_BATCH_MEMBERS: usize = 256;

pub(in crate::physical_runtime::anchored_records) fn ledger_name() -> AnchoredRecordName {
    AnchoredRecordName::new(LEDGER_NAME).expect("the staging ledger name is well formed")
}

/// The ledger payload naming one session, and its token.
pub(super) fn session_descriptor(
    runtime: RuntimeIdentity,
    ordinal: u64,
    target: AnchoredRecordName,
    expected_generation: u64,
) -> (Vec<u8>, StagingToken) {
    let mut descriptor = Vec::with_capacity(64);
    descriptor.extend_from_slice(b"worth.store.anchored-staging.session.v2");
    descriptor.extend_from_slice(&runtime.get().to_le_bytes());
    descriptor.extend_from_slice(&ordinal.to_le_bytes());
    descriptor.push(target.as_str().len() as u8);
    descriptor.extend_from_slice(target.as_str().as_bytes());
    descriptor.extend_from_slice(&expected_generation.to_le_bytes());
    let token = StagingToken(Sha256::digest(&descriptor).into());
    (descriptor, token)
}

/// The ledger value the anchor selects in one protected root.
pub(in crate::physical_runtime::anchored_records) struct LedgerHead {
    value: Arc<ValueMembership>,
}

impl LedgerHead {
    pub(super) fn generation(&self) -> u64 {
        self.value.selected.generation
    }

    /// Whether the session with `token` owns this ledger.
    pub(super) fn owned_by(&self, token: StagingToken) -> bool {
        *self.value.header.payload_sha256.bytes() == token.0
    }

    /// The selected frame as a locator, so the next stage can link to it.
    pub(in crate::physical_runtime::anchored_records) fn frame(
        &self,
    ) -> AnchoredRecordMemberLocator {
        frame_locator(self.value.selected, self.value.header)
    }

    /// Whether any record but the frame of an empty ledger remains staged.
    pub(super) fn holds_staged_records(&self) -> bool {
        !self.value.members.is_empty()
    }

    /// Verify the entire chain before planning to move or release any route.
    /// Every predecessor must be the adjacent generation at the same anchor
    /// and belong to the same session, except for the initial empty frame.
    pub(super) fn roster(
        &self,
        reader: &PhysicalRecordReader,
        interruption: Option<&worth_execution::ExecutionInterruptionView>,
    ) -> Result<LedgerRoster, AnchoredRecordPublicationFailure> {
        use crate::physical_runtime::anchored_publication::check_request;
        use AnchoredRecordPublicationFailure::{Interrupted, Read};

        let token = self.value.header.payload_sha256;
        let empty: [u8; 32] = Sha256::digest(EMPTY_LEDGER_PAYLOAD).into();
        let mut generation = self.generation();
        let mut roster = LedgerRoster {
            chunks: BTreeSet::new(),
            frames: vec![self.frame()],
        };
        let mut previous = roster
            .add_frame(generation, &self.value.members)
            .map_err(Read)?;
        while let Some(frame) = previous {
            check_request(interruption).map_err(Interrupted)?;
            // A frame with a predecessor is admitted only above generation one.
            generation -= 1;
            let selected = SelectedRecord {
                record: frame.record().persisted(),
                record_sha256: frame.sha256(),
                generation,
            };
            let value = read_verified_selected(
                reader,
                ledger_name(),
                selected,
                PayloadRetention::DigestOnly,
                None,
            )
            .map_err(Read)?;
            if value.header.record_bytes() != frame.length() {
                return Err(Read(damaged()));
            }
            roster.frames.push(frame);
            if value.members.is_empty() && *value.header.payload_sha256.bytes() == empty {
                break;
            }
            if value.header.payload_sha256 != token || value.members.is_empty() {
                return Err(Read(damaged()));
            }
            previous = roster.add_frame(generation, &value.members).map_err(Read)?;
        }
        Ok(roster)
    }
}

pub(super) struct LedgerRoster {
    chunks: BTreeSet<AnchoredRecordMemberLocator>,
    frames: Vec<AnchoredRecordMemberLocator>,
}

impl LedgerRoster {
    pub(super) fn lists(&self, locator: &AnchoredRecordMemberLocator) -> bool {
        self.chunks.contains(locator)
    }

    fn add_frame(
        &mut self,
        generation: u64,
        members: &[AnchoredRecordMemberLocator],
    ) -> Result<Option<AnchoredRecordMemberLocator>, AnchoredRecordReadFailure> {
        let (previous, chunks) = match members {
            [] => return Ok(None),
            chunks if generation == 1 => (None, chunks),
            [previous, chunks @ ..] if generation > 1 => (Some(*previous), chunks),
            _ => return Err(damaged()),
        };
        if chunks.is_empty()
            || chunks.len() > MAXIMUM_STAGE_BATCH_MEMBERS
            || chunks.len() > MAXIMUM_STAGED_CHUNKS - self.chunks.len()
        {
            return Err(damaged());
        }
        for chunk in chunks {
            if !self.chunks.insert(*chunk) {
                return Err(damaged());
            }
        }
        Ok(previous)
    }

    #[cfg(test)]
    pub(super) fn records(&self) -> impl Iterator<Item = AnchoredRecordMemberLocator> + '_ {
        self.chunks.iter().chain(&self.frames).copied()
    }

    /// Every record the ledger reaches less `adopted` (sorted, unique).
    pub(super) fn released_except(
        &self,
        adopted: &BTreeSet<PersistedRecordIdentity>,
    ) -> Vec<PersistedRecordIdentity> {
        self.chunks
            .iter()
            .chain(&self.frames)
            .map(|member| member.record().persisted())
            .filter(|record| !adopted.contains(record))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

fn frame_locator(
    selected: SelectedRecord,
    header: AnchoredRecordHeader,
) -> AnchoredRecordMemberLocator {
    AnchoredRecordMemberLocator::new(
        PhysicalRecordId::from_persisted(selected.record),
        selected.record_sha256,
        header.record_bytes(),
    )
}

fn damaged() -> AnchoredRecordReadFailure {
    AnchoredRecordReadFailure::Damaged(AnchoredRecordDamage::MalformedMemberTable)
}

impl AnchoredRecords<'_> {
    /// The ledger value `reader`'s root selects, verified; `None` when no
    /// ledger was ever published.
    pub(in crate::physical_runtime::anchored_records) fn ledger(
        &self,
        reader: &PhysicalRecordReader,
    ) -> Result<Option<LedgerHead>, AnchoredRecordReadFailure> {
        let name = ledger_name();
        let Some(anchor) = self.current_anchor(reader, name) else {
            return Ok(None);
        };
        let value = self.membership(reader, name, anchor)?;
        Ok(Some(LedgerHead { value }))
    }
}
