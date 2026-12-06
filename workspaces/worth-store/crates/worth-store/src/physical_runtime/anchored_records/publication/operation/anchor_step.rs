//! The anchor step: the value's record and its anchor advance, the single
//! commit point. For a staging session's final value the same root decision
//! also selects an emptied staging ledger, so the adopted members move from
//! the ledger to the value and every other ledger record is released in one
//! step: a crash leaves the old value with the full ledger, or the new value
//! with an empty one.
use super::super::super::frame::{AnchoredRecordHeader, HEADER_BYTES};
use super::super::super::membership::PreparedValueMembership;
use super::super::super::staging::{ledger_name, LedgerAdvance};
use super::admission::{FinalSelection, PublicationPlan};
use super::*;
use crate::physical_runtime::record_serving::{
    AnchoredRecordAdvance, AnchoredRecordAppend, DurableRecordAppend,
};
use sha2::{Digest, Sha256};

/// The emptied ledger value an anchor step selects.
pub(super) struct LedgerSelection {
    pub(super) membership: PreparedValueMembership,
    pub(super) record_sha256: [u8; 32],
    pub(super) generation: u64,
}

/// The ledger frame bytes an anchor step adds for `advance`.
pub(super) fn ledger_frame_bytes(advance: &LedgerAdvance) -> u64 {
    HEADER_BYTES as u64 + advance.payload.len() as u64
}

/// Encodes the value's record from the written-member locators and builds
/// the anchor step: one record per anchor, advances in name order.
pub(super) fn prepare(
    plan: &mut PublicationPlan,
    identity: AnchoredRecordPublicationIdentity,
    prefix: &[AnchoredRecordMemberLocator],
) -> Result<(DurableRecordAppend, FinalSelection), AnchoredRecordPublicationFailure> {
    plan.locators = plan.resolution.resolve(prefix);
    let record = plan.header.encode_record(&plan.locators, &plan.payload);
    plan.record_sha256 = Sha256::digest(&record).into();
    let mut records = vec![record];
    let mut advances = vec![AnchoredRecordAdvance {
        anchor: plan.name.anchor(),
        expected_generation: plan.expected_generation,
        next_generation: plan.expected_generation.saturating_add(1),
        record_index: 0,
        released: plan.released.clone(),
    }];
    let mut attempt_sha256 = plan.record_sha256;
    let ledger = plan.ledger.as_ref().map(|advance| {
        let generation = advance.expected_generation.saturating_add(1);
        let header =
            AnchoredRecordHeader::describe(ledger_name().anchor(), generation, advance.payload, 0);
        let record = header.encode_record(&[], advance.payload);
        let record_sha256: [u8; 32] = Sha256::digest(&record).into();
        attempt_sha256 = Sha256::new()
            .chain_update(plan.record_sha256)
            .chain_update(record_sha256)
            .finalize()
            .into();
        records.push(record);
        advances.push(AnchoredRecordAdvance {
            anchor: ledger_name().anchor(),
            expected_generation: advance.expected_generation,
            next_generation: generation,
            record_index: 1,
            released: Arc::from(advance.released.as_slice()),
        });
        LedgerSelection {
            membership: PreparedValueMembership::new(header, Vec::new()),
            record_sha256,
            generation,
        }
    });
    // The root step admits its advances only in ascending anchor order.
    advances.sort_by_key(|advance| advance.anchor);
    let append = AnchoredRecordAppend {
        records,
        advances,
        idempotency: super::super::material(
            plan.name,
            identity.generation,
            attempt_sha256,
            identity.runtime.get(),
        ),
        placement: plan.placement,
        deadline: plan.deadline,
    }
    .into_durable_append()
    .map_err(super::super::door_failure)?;
    let selection = FinalSelection {
        name: plan.name,
        membership: PreparedValueMembership::new(plan.header, std::mem::take(&mut plan.locators)),
        record_sha256: plan.record_sha256,
        ledger,
    };
    Ok((append, selection))
}

/// The value records an anchor step's completion must report: its own and,
/// for a final value, the ledger's.
pub(super) fn anchor_records(ledger: bool) -> usize {
    1 + usize::from(ledger)
}
