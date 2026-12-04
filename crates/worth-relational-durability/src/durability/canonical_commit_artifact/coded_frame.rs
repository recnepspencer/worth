//! Version 14 carriage: emit the canonical dedup coding of a logical payload
//! and expand a stored coding back to its exact logical bytes under a request.
use super::payload_dedup::{walk_operations, DedupPlan, StoredOperation};
use contracts::durability::canonical_commit_artifact::coded_payload::{
    CodedPayloadSeal, StoredCanonicalPayload, CODED_PAYLOAD_TAG, SEAL_LEN,
};
use contracts::durability::canonical_commit_artifact::frame::{
    CanonicalCommitArtifactHeader, HEADER_LEN,
};
use contracts::durability::canonical_commit_artifact::frame_contract::MAXIMUM_ARTIFACT_BYTES;
use contracts::durability::canonical_commit_artifact::frame_refusal::RelationalCanonicalCommitArtifactFrameRefusal as FrameRefusal;
use contracts::durability::canonical_commit_artifact::payload_digest::{
    RelationalCanonicalCommitArtifactDigest as Digest,
    RelationalCanonicalCommitArtifactDigestOwnerPort as _, RequestDigestDenial,
};
use contracts::durability::canonical_commit_artifact::readmission_refusal::RelationalCanonicalCommitArtifactRefusal as Refusal;
use contracts::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use contracts::execution::request_stage::checkpoint;
use worth_execution::{
    ExecutionImmutableBytes, ExecutionRequest, ExecutionRequestArrayBuilder,
    ExecutionRequestArrayDenial, MapKernelContext,
};
use worth_relational_contracts::internal_port as contracts;

/// The seal binding `plan`'s operations for `logical` to `header`.
pub(super) fn plan_seal<E>(
    plan: &DedupPlan,
    logical: &[u8],
    header: &CanonicalCommitArtifactHeader,
    mut charge: impl FnMut(u64) -> Result<(), E>,
) -> Result<[u8; SEAL_LEN], E> {
    let mut seal = CodedPayloadSeal::new(header.position.0, header.commit_id.0, &header.digest);
    let mut pending = 0_u64;
    plan.emit_operations(logical, |bytes| {
        seal.update(bytes);
        pending += bytes.len() as u64;
        if pending >= 4096 {
            charge(pending)?;
            pending = 0;
        }
        Ok(())
    })?;
    if pending != 0 {
        charge(pending)?;
    }
    Ok(seal.finish())
}

/// Emit the complete coded payload: tag, seal and operations.
pub(super) fn emit_coded_payload<E>(
    plan: &DedupPlan,
    logical: &[u8],
    seal: &[u8; SEAL_LEN],
    mut sink: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<(), E> {
    sink(&[CODED_PAYLOAD_TAG])?;
    sink(seal)?;
    plan.emit_operations(logical, sink)
}

/// The exact logical payload of a stored coded payload, or `None` for a
/// payload stored as its logical bytes. The expansion is request-funded,
/// re-proves the header's logical digest, and must be the single canonical
/// coding of the bytes it produces.
pub(super) fn expand_stored(
    header: &CanonicalCommitArtifactHeader,
    payload: &[u8],
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<Option<ExecutionImmutableBytes>, Refusal> {
    let StoredCanonicalPayload::Coded { operations, .. } =
        StoredCanonicalPayload::classify(payload).map_err(Refusal::Frame)?
    else {
        return Ok(None);
    };
    let maximum = MAXIMUM_ARTIFACT_BYTES - HEADER_LEN;
    let shape = || Refusal::Frame(FrameRefusal::InvalidPayloadShape);
    let mut scanned = 0_u64;
    let len = walk_operations(operations, maximum, shape, |part| {
        let weight = match part {
            StoredOperation::Literal(bytes) => bytes.len().max(1) as u64,
            StoredOperation::Copy { .. } => 16,
        };
        scanned += weight;
        if scanned >= 4096 {
            checkpoint(context, scanned).map_err(|cause| Refusal::Request(cause.into()))?;
            scanned = 0;
        }
        Ok(())
    })?;
    if scanned != 0 {
        checkpoint(context, scanned).map_err(|cause| Refusal::Request(cause.into()))?;
    }
    let mut logical =
        ExecutionRequestArrayBuilder::<u8>::allocate(*execution, len).map_err(array_refusal)?;
    let mut staging = [0_u8; 4096];
    walk_operations(operations, maximum, shape, |part| {
        let charge = |context: &mut MapKernelContext<'_, '_>, bytes: usize| {
            checkpoint(context, bytes as u64).map_err(|cause| Refusal::Request(cause.into()))
        };
        match part {
            StoredOperation::Literal(bytes) => {
                for chunk in bytes.chunks(staging.len()) {
                    charge(context, chunk.len())?;
                    logical.extend_from_slice(chunk).map_err(array_refusal)?;
                }
            }
            StoredOperation::Copy { len, distance } => {
                let mut source = logical.len() - distance;
                let end = source + len;
                while source < end {
                    let step = (end - source).min(staging.len());
                    charge(context, step)?;
                    staging[..step].copy_from_slice(&logical.elements()[source..source + step]);
                    logical
                        .extend_from_slice(&staging[..step])
                        .map_err(array_refusal)?;
                    source += step;
                }
            }
        }
        Ok(())
    })?;
    let logical = logical
        .seal()
        .map_err(array_refusal)?
        .into_immutable_bytes();
    let digest = Digest::of_payload_for_request(
        header.position.0,
        header.commit_id.0,
        logical.bytes(),
        context,
    )
    .map_err(|cause| match cause {
        RequestDigestDenial::Inner(cause) => Refusal::Frame(cause),
        RequestDigestDenial::Request(cause) => Refusal::Request(cause),
    })?;
    header.require_digest(digest).map_err(Refusal::Frame)?;
    if !is_canonical_coding(logical.bytes(), operations, execution, context)? {
        return Err(Refusal::NonCanonicalPayload);
    }
    Ok(Some(logical))
}

fn is_canonical_coding(
    logical: &[u8],
    operations: &[u8],
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<bool, Refusal> {
    let scratch = super::payload_dedup::plan_scratch_bytes(logical.len())
        .ok_or(Refusal::Request(Cause::ChargedBytesOverflow))?;
    let _scratch = execution
        .reserve_retained_memory_in_stage(context, scratch)
        .map_err(|cause| Refusal::Request(cause.into()))?;
    let Some(plan) = DedupPlan::build(logical, |bytes| {
        checkpoint(context, bytes).map_err(|cause| Refusal::Request(cause.into()))
    })?
    else {
        return Ok(false);
    };
    plan.matches_operations_with_charge(logical, operations, |bytes| {
        checkpoint(context, bytes).map_err(|cause| Refusal::Request(cause.into()))
    })
}

fn array_refusal(cause: ExecutionRequestArrayDenial) -> Refusal {
    match cause {
        ExecutionRequestArrayDenial::Request(cause) => Refusal::Request(cause.into()),
        ExecutionRequestArrayDenial::Allocation(cause) => {
            Refusal::Request(match cause.classify() {
                worth_execution::ExecutionAllocationDenialClass::Request(cause) => cause.into(),
                worth_execution::ExecutionAllocationDenialClass::Physical(_) => {
                    Cause::AllocationFailed
                }
            })
        }
    }
}
