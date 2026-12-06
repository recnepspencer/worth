//! The staging ledger: one Store-owned anchored value whose member table
//! lists every record staging wrote and has not yet released.
//!
//! Its members are the staged chunks and the ledger's own superseded frames,
//! carried forward by each stage; its selected record is the latest frame.
//! The ledger's payload names the session that owns it. Every record the
//! ledger reaches is listed by no other anchor's value, so releasing the
//! ledger's records, less those a finalized value adopts in the same root
//! step, never releases a live member.

use std::collections::BTreeSet;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use worth_store_physical_format::PersistedRecordIdentity;

use super::super::membership::ValueMembership;
use super::super::{AnchoredRecordMemberLocator, AnchoredRecordName, AnchoredRecords};
use super::member::StagingToken;
use crate::physical_runtime::{PhysicalRecordId, PhysicalRecordReader, RuntimeIdentity};

/// The ledger's anchor name. Reserved: only the staging door publishes it.
const LEDGER_NAME: &str = "store.anchored-staging";

/// The payload of a ledger no session owns.
pub(super) const EMPTY_LEDGER_PAYLOAD: &[u8] = b"worth.store.anchored-staging.empty.v1";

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
    descriptor.extend_from_slice(b"worth.store.anchored-staging.session.v1");
    descriptor.extend_from_slice(&runtime.get().to_le_bytes());
    descriptor.extend_from_slice(&ordinal.to_le_bytes());
    descriptor.push(target.as_str().len() as u8);
    descriptor.extend_from_slice(target.as_str().as_bytes());
    descriptor.extend_from_slice(&expected_generation.to_le_bytes());
    let token = StagingToken(Sha256::digest(&descriptor).into());
    (descriptor, token)
}

/// The ledger value the anchor selects in one protected root.
pub(in crate::physical_runtime::anchored_records) struct LedgerValue {
    pub(super) value: Arc<ValueMembership>,
}

impl LedgerValue {
    pub(super) fn generation(&self) -> u64 {
        self.value.selected.generation
    }

    /// Whether the session with `token` owns this ledger.
    pub(super) fn owned_by(&self, token: StagingToken) -> bool {
        *self.value.header.payload_sha256.bytes() == token.0
    }

    /// The selected frame as a locator, so the next stage can carry it.
    pub(in crate::physical_runtime::anchored_records) fn frame(
        &self,
    ) -> AnchoredRecordMemberLocator {
        AnchoredRecordMemberLocator::new(
            PhysicalRecordId::from_persisted(self.value.selected.record),
            self.value.selected.record_sha256,
            self.value.header.record_bytes(),
        )
    }

    /// Whether any record but the frame of an empty ledger remains staged.
    pub(super) fn holds_staged_records(&self) -> bool {
        !self.value.members.is_empty()
    }

    pub(super) fn members(&self) -> &[AnchoredRecordMemberLocator] {
        &self.value.members
    }

    pub(super) fn lists(&self, locator: &AnchoredRecordMemberLocator) -> bool {
        self.value.lists(locator)
    }

    /// Every record the ledger reaches less `adopted` (sorted, unique).
    pub(super) fn released_except(
        &self,
        adopted: &BTreeSet<PersistedRecordIdentity>,
    ) -> Vec<PersistedRecordIdentity> {
        self.value
            .members
            .iter()
            .map(|member| member.record().persisted())
            .chain(std::iter::once(self.value.selected.record))
            .filter(|record| !adopted.contains(record))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

impl AnchoredRecords<'_> {
    /// The ledger value `reader`'s root selects, verified; `None` when no
    /// ledger was ever published.
    pub(in crate::physical_runtime::anchored_records) fn ledger(
        &self,
        reader: &PhysicalRecordReader,
    ) -> Result<Option<LedgerValue>, super::super::AnchoredRecordReadFailure> {
        let name = ledger_name();
        let Some(anchor) = self.current_anchor(reader, name) else {
            return Ok(None);
        };
        let value = self.membership(reader, name, anchor)?;
        Ok(Some(LedgerValue { value }))
    }
}
