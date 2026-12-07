//! The v14 frame's normalized body and its stored-byte seal.

use super::value_table::{self, Failure, Normalization, Work};
use contracts::durability::canonical_commit_artifact::frame::CanonicalCommitArtifactHeader;
use contracts::durability::canonical_commit_artifact::frame_refusal::RelationalCanonicalCommitArtifactFrameRefusal as FrameRefusal;
use contracts::durability::canonical_commit_artifact::payload_digest::streaming::StreamingPayloadDigest;
use contracts::durability::canonical_commit_artifact::payload_digest::{
    RelationalCanonicalCommitArtifactDigest as Digest,
    RelationalCanonicalCommitArtifactDigestOwnerPort as _, RequestDigestDenial,
};
use contracts::durability::canonical_commit_artifact::readmission_refusal::RelationalCanonicalCommitArtifactRefusal as Refusal;
use contracts::durability::canonical_commit_artifact::value_table_payload::{
    self, NormalizedPayloadSeal, LENGTH_LEN, PREFIX_LEN, SEAL_LEN,
};
use contracts::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use contracts::execution::request_stage::checkpoint;
use worth_execution::{
    ExecutionImmutableBytes, ExecutionRequest, ExecutionRequestArrayBuilder,
    ExecutionRequestArrayDenial, MapKernelContext,
};
use worth_relational_contracts::internal_port as contracts;

pub(super) fn payload_len(plan: &Normalization) -> usize {
    plan.body_len() + PREFIX_LEN
}

pub(super) fn seal<E>(
    plan: &Normalization,
    logical: &[&[u8]],
    logical_len: usize,
    header: &CanonicalCommitArtifactHeader,
    mut charge: impl FnMut(u64) -> Result<(), E>,
) -> Result<[u8; SEAL_LEN], E> {
    let mut seal =
        NormalizedPayloadSeal::new(header.position.0, header.commit_id.0, &header.digest);
    seal.update(&(logical_len as u64).to_le_bytes());
    let mut pending = LENGTH_LEN;
    plan.emit(logical, |bytes| {
        for part in bytes.chunks(4096) {
            seal.update(part);
            pending += part.len();
            if pending >= 4096 {
                charge(pending as u64)?;
                pending = 0;
            }
        }
        Ok(())
    })?;
    charge(pending as u64)?;
    Ok(seal.finish())
}

pub(super) fn emit<E>(
    plan: &Normalization,
    logical: &[&[u8]],
    logical_len: usize,
    seal: &[u8; SEAL_LEN],
    mut sink: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<(), E> {
    sink(seal)?;
    sink(&(logical_len as u64).to_le_bytes())?;
    plan.emit(logical, sink)
}

pub(super) enum LogicalPayload<'a> {
    Borrowed(&'a [u8]),
    Expanded(ExecutionImmutableBytes),
}

impl LogicalPayload<'_> {
    pub(super) fn bytes(&self) -> &[u8] {
        match self {
            Self::Expanded(owner) => owner.bytes(),
            Self::Borrowed(bytes) => bytes,
        }
    }
}

/// Expand references into funded bytes, prove the existing logical commit
/// identity, and carry those bytes into relational admission.
pub(super) fn expand<'a>(
    header: &CanonicalCommitArtifactHeader,
    payload: &'a [u8],
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<LogicalPayload<'a>, Refusal> {
    let (_, body) = value_table_payload::split(payload).map_err(Refusal::Frame)?;
    let (length, tokens) = body.split_first_chunk().ok_or_else(shape)?;
    let len = usize::try_from(u64::from_le_bytes(*length))
        .ok()
        .filter(|len| *len >= tokens.len())
        .ok_or_else(shape)?;
    let logical = if len == tokens.len() {
        // Every reference strictly shrinks its token. An unchanged length
        // proves that direct borrowing is possible after shape validation.
        decode_tokens(tokens, len, execution, context, |_, _| Ok(()))?;
        LogicalPayload::Borrowed(tokens)
    } else {
        // The recorded length is data. Prove it from bounded table references
        // before allocating an expanded buffer, even under a serial request.
        decode_tokens(tokens, len, execution, context, |_, _| Ok(()))?;
        let mut output =
            ExecutionRequestArrayBuilder::<u8>::allocate(*execution, len).map_err(array_refusal)?;
        decode_tokens(tokens, len, execution, context, |_, bytes| {
            for part in bytes.chunks(4096) {
                execution
                    .check_live()
                    .map_err(|cause| Refusal::Request(cause.into()))?;
                output.extend_from_slice(part).map_err(array_refusal)?;
            }
            Ok(())
        })?;
        LogicalPayload::Expanded(output.seal_immutable_bytes().map_err(array_refusal)?)
    };
    let bytes = logical.bytes();
    let digest =
        Digest::of_payload_for_request(header.position.0, header.commit_id.0, bytes, context)
            .map_err(|cause| match cause {
                RequestDigestDenial::Inner(cause) => Refusal::Frame(cause),
                RequestDigestDenial::Request(cause) => Refusal::Request(cause),
            })?;
    header.require_digest(digest).map_err(Refusal::Frame)?;
    Ok(logical)
}

/// Prove the header's logical digest without materializing the logical
/// payload: the table references expand straight into the streaming field
/// digest. Memory is the value table and the digest's nesting stack, never
/// the expansion, so verifying a frame costs no more than holding it. The
/// leaves alone do not fix the outer map, so its framing must also be the
/// canonical encoder's, as readmission's re-encoding requires.
/// O(stored + logical) work, all charged to the request.
pub(super) fn verify_logical_digest(
    header: &CanonicalCommitArtifactHeader,
    payload: &[u8],
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<(), Refusal> {
    let (_, body) = value_table_payload::split(payload).map_err(Refusal::Frame)?;
    let (length, tokens) = body.split_first_chunk().ok_or_else(shape)?;
    let len = usize::try_from(u64::from_le_bytes(*length))
        .ok()
        .filter(|len| *len >= tokens.len())
        .ok_or_else(shape)?;
    let mut digest = StreamingPayloadDigest::new(header.position.0, header.commit_id.0, len as u64);
    decode_tokens(tokens, len, execution, context, |context, bytes| {
        for part in bytes.chunks(4096) {
            checkpoint(context, part.len() as u64)
                .map_err(|cause| Refusal::Request(cause.into()))?;
            digest.update(part).map_err(Refusal::Frame)?;
        }
        Ok(())
    })?;
    let canonical = digest.is_canonical_framing();
    header
        .require_digest(digest.finish().map_err(Refusal::Frame)?)
        .map_err(Refusal::Frame)?;
    if !canonical {
        return Err(Refusal::NonCanonicalPayload);
    }
    Ok(())
}

fn decode_tokens(
    tokens: &[u8],
    len: usize,
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
    mut sink: impl FnMut(&mut MapKernelContext<'_, '_>, &[u8]) -> Result<(), Refusal>,
) -> Result<(), Refusal> {
    // Table work and the sink alternate; neither runs inside the other.
    let context = std::cell::RefCell::new(context);
    value_table::decode(
        tokens,
        len,
        |work| {
            let mut context = context.borrow_mut();
            match work {
                Work::Scan(bytes) => checkpoint(&mut context, bytes as u64)
                    .map(|()| None)
                    .map_err(|cause| Refusal::Request(cause.into())),
                Work::Reserve(bytes) => execution
                    .reserve_retained_memory_in_stage(&context, bytes)
                    .map_err(|cause| Refusal::Request(cause.into())),
            }
        },
        |bytes| sink(&mut context.borrow_mut(), bytes),
    )
    .map_err(|failure| match failure {
        Failure::Malformed => shape(),
        Failure::Allocation => Refusal::Request(Cause::AllocationFailed),
        Failure::Request(cause) => cause,
    })
}

fn shape() -> Refusal {
    Refusal::Frame(FrameRefusal::InvalidPayloadShape)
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
