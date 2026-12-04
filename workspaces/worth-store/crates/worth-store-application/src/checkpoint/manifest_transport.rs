//! Span a large Home manifest across the same anchored publication's members.
//! The inline descriptor names the ordered tail of that protected member
//! table and binds the exact reconstructed owner frame.

use sha2::{Digest, Sha256};
use worth_execution::{
    ExecutionImmutableBytes, ExecutionMemoryReservation, ExecutionRequest,
    ExecutionRequestArrayBuilder,
};
use worth_store::physical_runtime::{
    AnchoredRecordMember, AnchoredRecordReadMembership, AnchoredRecords,
};

use super::{ApplicationHomeCheckpointDenial as Denial, HomeManifestDenial};
use crate::frame_encoding::{self, EncodedHomeFrame};

const MAGIC: &[u8; 8] = b"WAPHEXT1";
const DESCRIPTOR_BYTES: usize = MAGIC.len() + 8 + 8 + 32;
const EXTENT_BYTES: usize = 4 << 20;
const MAXIMUM_FRAME_BYTES: usize = 1 << 30;

pub(super) fn prepare(
    payload: EncodedHomeFrame,
    members: &mut Vec<AnchoredRecordMember>,
    maximum_inline_bytes: u64,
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
        .reserve_retained_memory(length.checked_add(backing).ok_or(Denial::SizeLimit)? as u64)
        .map_err(Denial::Execution)?;
    members
        .try_reserve_exact(count)
        .map_err(|_| Denial::SizeLimit)?;
    let mut full = Sha256::new();
    for extent in payload.bytes.chunks(EXTENT_BYTES) {
        let mut bytes = Vec::with_capacity(extent.len());
        let mut sha = Sha256::new();
        for piece in extent.chunks(64 << 10) {
            charge(request, piece.len())?;
            full.update(piece);
            sha.update(piece);
            bytes.extend_from_slice(piece);
        }
        members.push(AnchoredRecordMember::New {
            key: sha.finalize().into(),
            bytes,
        });
    }
    let descriptor = frame_encoding::encode(DESCRIPTOR_BYTES, request, |bytes| {
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&(length as u64).to_le_bytes());
        bytes.extend_from_slice(&(first as u64).to_le_bytes());
        bytes.extend_from_slice(&full.finalize());
    })
    .map_err(Denial::Execution)?;
    Ok((descriptor, memory))
}

pub(super) fn expand(
    bytes: &[u8],
    records: &AnchoredRecords<'_>,
    membership: &AnchoredRecordReadMembership,
    request: &ExecutionRequest<'_, '_>,
) -> Result<Option<ExecutionImmutableBytes>, Denial> {
    let Some(descriptor) = bytes.strip_prefix(MAGIC) else {
        return Ok(None);
    };
    let malformed = || Denial::Manifest(HomeManifestDenial::Malformed);
    let (length, descriptor) = descriptor.split_first_chunk::<8>().ok_or_else(malformed)?;
    let (first, digest) = descriptor.split_first_chunk::<8>().ok_or_else(malformed)?;
    let length = usize::try_from(u64::from_le_bytes(*length))
        .ok()
        .filter(|length| (1..=MAXIMUM_FRAME_BYTES).contains(length))
        .ok_or_else(malformed)?;
    let first = usize::try_from(u64::from_le_bytes(*first)).map_err(|_| malformed())?;
    let members = membership.membership().members();
    let tail = members.get(first..).ok_or_else(malformed)?;
    if digest.len() != 32 || length.div_ceil(EXTENT_BYTES) != tail.len() {
        return Err(malformed());
    }
    for (index, member) in tail.iter().enumerate() {
        let expected = (length - index * EXTENT_BYTES).min(EXTENT_BYTES);
        if member.length() != expected as u64 {
            return Err(malformed());
        }
    }

    let mut output =
        ExecutionRequestArrayBuilder::allocate(*request, length).map_err(Denial::Payload)?;
    let mut full = Sha256::new();
    let mut scratch = [0; 64 << 10];
    for index in first..members.len() {
        let mut stream = records
            .open_read_member(membership, index, EXTENT_BYTES as u64)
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
    if output.len() != length || full.finalize().as_slice() != digest {
        return Err(malformed());
    }
    output
        .seal_immutable_bytes()
        .map(Some)
        .map_err(Denial::Payload)
}

fn charge(request: &ExecutionRequest<'_, '_>, bytes: usize) -> Result<(), Denial> {
    request
        .run_native_with_checkpoint(|context| context.checkpoint(bytes as u64))
        .map_err(Denial::Execution)?
        .0
        .map_err(|cause| Denial::Execution(worth_execution::WorkCeilingDenial::Stopped(cause)))
}
