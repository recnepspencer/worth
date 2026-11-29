//! Frame the live transition while retaining the original request's custody.
use super::frame::{BranchTransitionArtifactHeader, DIGEST_OFFSET, HEADER_LEN};
use super::payload_wire::TransitionPayloadRef;
use super::{RelationalBranchTransitionArtifact as Artifact, RelationalBranchTransitionArtifactEncodeDenial as Denial};
use crate::durability::artifact_payload_emission::request::{extend_length, named_to};
use sha2::{Digest as _, Sha256};
use worth_execution::{ExecutionRequest, ExecutionRequestArrayBuilder, ExecutionRequestArrayDenial, MapKernelContext};
use worth_relational_branch::internal_port::branch::transition::positioned::PositionedBranchTransition;
use worth_relational_contracts::internal_port::durability::branch_transition_artifact::payload_digest::{RelationalBranchTransitionArtifactDigest as Digest, RelationalBranchTransitionArtifactDigestOwnerPort as _};

impl Artifact {
    pub(crate) fn from_positioned_request(
        transition: &PositionedBranchTransition,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Denial> {
        let (result, _) = execution
            .run_native_with_checkpoint(|context| encode(transition, execution, context))
            .map_err(Denial::Request)?;
        result
    }
}

fn encode(
    transition: &PositionedBranchTransition,
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<Artifact, Denial> {
    let payload = TransitionPayloadRef::new(transition);
    let mut payload_len = 0;
    named_to(
        &payload,
        |bytes| {
            payload_len = extend_length(payload_len, bytes).ok_or(Denial::FrameSizeOverflow)?;
            for chunk in bytes.chunks(4096) {
                checkpoint(context, chunk.len())?;
            }
            Ok(())
        },
        serialization,
    )?;
    let frame_len = HEADER_LEN
        .checked_add(payload_len)
        .ok_or(Denial::FrameSizeOverflow)?;
    let header = BranchTransitionArtifactHeader {
        sequence: transition.sequence(),
        follows: transition.follows(),
        digest: Digest::unsealed(),
    };
    let mut frame =
        ExecutionRequestArrayBuilder::allocate(*execution, frame_len).map_err(allocation)?;
    checkpoint(context, HEADER_LEN)?;
    frame
        .extend_from_slice(&header.emit(payload_len as u64))
        .map_err(allocation)?;
    named_to(
        &payload,
        |bytes| {
            for chunk in bytes.chunks(4096) {
                checkpoint(context, chunk.len())?;
                frame.extend_from_slice(chunk).map_err(allocation)?;
            }
            Ok(())
        },
        serialization,
    )?;
    if frame.len() != frame_len {
        return Err(Denial::CountEmissionMismatch {
            counted: payload_len,
            emitted: frame.len().saturating_sub(HEADER_LEN),
        });
    }
    let mut hash = Sha256::new();
    for chunk in frame.elements()[HEADER_LEN..].chunks(4096) {
        checkpoint(context, chunk.len())?;
        hash.update(chunk);
    }
    let digest = Digest::recorded(hash.finalize().into());
    for (index, byte) in digest.as_bytes().iter().copied().enumerate() {
        frame
            .replace_initialized(DIGEST_OFFSET + index, byte)
            .map_err(allocation)?;
    }
    Ok(Artifact {
        bytes: frame.seal_immutable_bytes().map_err(allocation)?,
        header: BranchTransitionArtifactHeader { digest, ..header },
    })
}

fn checkpoint(context: &mut MapKernelContext<'_, '_>, bytes: usize) -> Result<(), Denial> {
    let stop = if context.has_accounting() {
        context.checkpoint(bytes as u64)
    } else {
        context.poll()
    };
    stop.map_err(|cause| Denial::Request(worth_execution::WorkCeilingDenial::Stopped(cause)))
}

fn serialization(cause: rmp_serde::encode::Error) -> Denial {
    Denial::PayloadEncoding {
        detail: cause.to_string(),
    }
}

fn allocation(cause: ExecutionRequestArrayDenial) -> Denial {
    match cause {
        ExecutionRequestArrayDenial::Request(cause) => Denial::Request(cause.into()),
        ExecutionRequestArrayDenial::Allocation(cause) => Denial::Allocation(cause),
    }
}
