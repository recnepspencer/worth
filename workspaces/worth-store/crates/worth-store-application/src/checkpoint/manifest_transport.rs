//! Span a large Home manifest across the same anchored publication's members.
//! The inline descriptor names the ordered tail of that protected member
//! table and binds the exact reconstructed owner frame.

use sha2::{Digest, Sha256};
use worth_execution::{
    ExecutionImmutableBytes, ExecutionMemoryReservation, ExecutionRequest,
    ExecutionRequestArrayBuilder,
};
use worth_relational::facade::durability::RelationalDurableMemberLocator;
use worth_store::physical_runtime::{
    encode_anchored_extent_descriptor, AnchoredRecordMember, AnchoredRecordReadMembership,
    AnchoredRecords, ANCHORED_RECORD_EXTENT_BYTES as EXTENT_BYTES,
};
use worth_store_relational::{RelationalCheckpointStaging, RelationalSectionCheckpointDenial};

use super::{ApplicationHomeCheckpointDenial as Denial, HomeManifestDenial};
use crate::frame_encoding::{self, EncodedHomeFrame};

const MAXIMUM_FRAME_BYTES: usize = 1 << 30;

pub(super) fn prepare(
    payload: EncodedHomeFrame,
    members: &mut Vec<AnchoredRecordMember>,
    maximum_inline_bytes: u64,
    (staging, records): (&mut RelationalCheckpointStaging, &AnchoredRecords<'_>),
    request: &ExecutionRequest<'_, '_>,
) -> Result<(EncodedHomeFrame, Option<ExecutionMemoryReservation>), Denial> {
    // Reserve room in the final physical record for the member table even
    // when its owner frame by itself would almost fill a batch.
    if payload.bytes.len() as u64 <= maximum_inline_bytes / 2 {
        return Ok((payload, None));
    }
    let length = payload.bytes.len();
    let first = members.len();
    let count = length.div_ceil(EXTENT_BYTES);
    let backing = std::alloc::Layout::array::<AnchoredRecordMember>(count)
        .map_err(|_| Denial::SizeLimit)?
        .size();
    let memory = request
        .reserve_retained_memory(backing as u64)
        .map_err(Denial::Execution)?;
    members
        .try_reserve_exact(count)
        .map_err(|_| Denial::SizeLimit)?;
    let mut full = Sha256::new();
    for extent in payload.bytes.chunks(EXTENT_BYTES) {
        let mut bytes = ExecutionRequestArrayBuilder::allocate(*request, extent.len())
            .map_err(Denial::Payload)?;
        let mut sha = Sha256::new();
        for piece in extent.chunks(64 << 10) {
            charge(request, piece.len())?;
            full.update(piece);
            sha.update(piece);
            bytes.extend_from_slice(piece).map_err(Denial::Payload)?;
        }
        let locator = RelationalDurableMemberLocator {
            sha256: sha.finalize().into(),
            length: extent.len() as u64,
        };
        let bytes = bytes.seal_immutable_bytes().map_err(Denial::Payload)?;
        let member = staging
            .stage_member(records, locator, bytes, None)
            .map_err(|cause| Denial::Native(RelationalSectionCheckpointDenial::Staging(cause)))?;
        members.push(AnchoredRecordMember::Staged { member });
    }
    drop(payload);
    let descriptor =
        encode_anchored_extent_descriptor(length as u64, first, full.finalize().into());
    let descriptor = frame_encoding::encode_home_frame(descriptor.len(), request, |bytes| {
        bytes.extend_from_slice(&descriptor);
    })
    .map_err(Denial::Execution)?;
    Ok((descriptor, memory))
}

pub(super) fn expand(
    bytes: &[u8],
    records: &AnchoredRecords<'_>,
    membership: &AnchoredRecordReadMembership,
    request: &ExecutionRequest<'_, '_>,
) -> Result<Option<(ExecutionImmutableBytes, AnchoredRecordReadMembership)>, Denial> {
    let Some((membership, first)) = membership
        .admit_extent_descriptor(bytes, MAXIMUM_FRAME_BYTES as u64)
        .map_err(Denial::Read)?
    else {
        return Ok(None);
    };
    let (length, digest) = membership.payload_commitment();
    let length = usize::try_from(length).map_err(|_| Denial::SizeLimit)?;
    let end = membership.membership().members().len();
    let mut output =
        ExecutionRequestArrayBuilder::allocate(*request, length).map_err(Denial::Payload)?;
    let mut full = Sha256::new();
    let mut scratch = [0; 64 << 10];
    for index in first..end {
        let mut stream = records
            .open_read_member(&membership, index, EXTENT_BYTES as u64)
            .map_err(Denial::PayloadMember)?;
        loop {
            request.consult().map_err(Denial::Execution)?;
            let count = stream
                .read_next(&mut scratch)
                .map_err(Denial::PayloadMember)?;
            if count == 0 {
                break;
            }
            charge(request, count)?;
            full.update(&scratch[..count]);
            output
                .extend_from_slice(&scratch[..count])
                .map_err(Denial::Payload)?;
        }
    }
    if output.len() != length || <[u8; 32]>::from(full.finalize()) != digest {
        return Err(Denial::Manifest(HomeManifestDenial::Malformed));
    }
    let bytes = output.seal_immutable_bytes().map_err(Denial::Payload)?;
    Ok(Some((bytes, membership)))
}

fn charge(request: &ExecutionRequest<'_, '_>, bytes: usize) -> Result<(), Denial> {
    request
        .run_native_with_checkpoint(|context| context.checkpoint(bytes as u64))
        .map_err(Denial::Execution)?
        .0
        .map_err(|cause| Denial::Execution(worth_execution::WorkCeilingDenial::Stopped(cause)))
}
