//! Bounded physical members of one original canonical frame. Checkpoint
//! membership lists every piece, while the roster also commits to the exact
//! original frame bytes across those pieces.

use std::sync::Arc;

use super::inventory::CanonicalCheckpointMember;
use crate::durability::data::{
    RelationalCheckpointMember, RelationalCheckpointMemberKind as Kind,
    RelationalCheckpointMemberPlacement, RelationalNativeCheckpointCaptureDenial as Denial,
};
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use worth_execution::{
    ExecutionImmutableBytes, ExecutionOrderedMap, ExecutionRequest, ExecutionRequestArrayBuilder,
};
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::{
    durability::medium::cold_source::RelationalDurableMemberLocator as Locator,
    storage::data::member_frame::locator_for_request,
};

/// Leaves physical Store publication metadata room even in the small
/// Directory WAL profiles used for recovery.
const MEMBER_BYTES: usize = 4 << 20;

pub(crate) type CanonicalPayloads = ExecutionOrderedMap<Locator, RelationalCheckpointMember>;

pub(crate) fn capture(
    position: PatchStreamPosition,
    bytes: ExecutionImmutableBytes,
    payloads: &mut CanonicalPayloads,
    placement: &mut RelationalCheckpointMemberPlacement<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<CanonicalCheckpointMember, Denial> {
    let member = locator_for_request(request, bytes.bytes()).map_err(Denial::Request)?;
    let mut row = CanonicalCheckpointMember {
        position,
        member,
        parts: None,
        parts_memory: None,
    };
    if bytes.len() <= MEMBER_BYTES {
        if !payloads.contains_key(&member) {
            let placed = placement.place(Kind::Permanent, member, bytes, request)?;
            insert(payloads, &placed, request)?;
        }
        return Ok(row);
    }

    let count = bytes.len().div_ceil(MEMBER_BYTES);
    let metadata = std::alloc::Layout::array::<Locator>(count).map_err(|_| {
        Denial::Request(
            contracts::execution::denial_cause::RelationalExecutionDenialCause::MemoryOverflow,
        )
    })?;
    let memory = request
        .reserve_retained_memory((metadata.size() + 4 * size_of::<usize>()) as u64)
        .map_err(|cause| Denial::Request(cause.into()))?;
    let mut parts = Vec::with_capacity(count);
    for piece in bytes.chunks(MEMBER_BYTES) {
        let locator = locator_for_request(request, piece).map_err(Denial::Request)?;
        if !payloads.contains_key(&locator) {
            let mut output = ExecutionRequestArrayBuilder::allocate(*request, piece.len())
                .map_err(super::capture::array_capture_stop)?;
            for bytes in piece.chunks(4096) {
                request
                    .consult()
                    .map_err(|cause| Denial::Request(cause.into()))?;
                output
                    .extend_from_slice(bytes)
                    .map_err(super::capture::array_capture_stop)?;
            }
            let bytes = output
                .seal_immutable_bytes()
                .map_err(super::capture::array_capture_stop)?;
            let placed = placement.place(Kind::Permanent, locator, bytes, request)?;
            insert(payloads, &placed, request)?;
        }
        parts.push(locator);
    }
    row.parts = Some(parts.into());
    row.parts_memory = memory.map(Arc::new);
    Ok(row)
}

pub(crate) fn insert(
    payloads: &mut CanonicalPayloads,
    member: &RelationalCheckpointMember,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    payloads
        .insert_cloned_native_for_request(&member.locator(), member, *request)
        .map_err(|cause| {
            super::capture::capture_stop(contracts::durability::data::recovery_stop::map_stop(
                cause,
            ))
        })?;
    Ok(())
}
