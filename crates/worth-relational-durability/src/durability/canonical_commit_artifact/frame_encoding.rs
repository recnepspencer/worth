//! Frame encoding retains the genuine request: a prepared owner is framed in
//! one serializer pass; a bare positioned commit is counted, emitted and hashed.
use super::coded_frame::{emit_coded_payload, plan_seal};
use super::payload_dedup::{plan_scratch_bytes, DedupPlan};
use super::payload_wire::ArtifactPayloadRef;
use super::verified_frame::VerifiedCanonicalCommitFrame;
use super::PreparedOriginalCanonicalPayload;
use contracts::durability::artifact_payload_emission::request::named_to;
use contracts::durability::canonical_commit_artifact::encode_denial::RelationalCanonicalCommitArtifactEncodeDenial as Denial;
use contracts::durability::canonical_commit_artifact::frame::{
    CanonicalCommitArtifactHeader, DIGEST_OFFSET, HEADER_LEN,
};
use contracts::durability::canonical_commit_artifact::frame_contract::MAXIMUM_ARTIFACT_BYTES;
use contracts::durability::canonical_commit_artifact::payload_digest::{
    RelationalCanonicalCommitArtifactDigest as Digest,
    RelationalCanonicalCommitArtifactDigestOwnerPort as _,
};
use contracts::execution::request_stage::{checkpoint, optional_stage};
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use worth_execution::{
    ExecutionImmutableBytes, ExecutionRequest, ExecutionRequestArrayBuilder,
    ExecutionRequestArrayDenial, MapKernelContext,
};
use worth_relational_branch::internal_port::history::data::positioned_canonical_commit::PositionedCanonicalCommit;
use worth_relational_contracts::internal_port as contracts;

/// Frame a positioned commit with no prepared owner: count, emit and hash.
pub(crate) fn encode_canonical_frame_for_request(
    commit: &PositionedCanonicalCommit,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<VerifiedCanonicalCommitFrame, Denial> {
    let payload = ArtifactPayloadRef::new(commit.position(), commit.envelope());
    let header = CanonicalCommitArtifactHeader {
        position: commit.position(),
        commit_id: commit.commit.commit_id,
        digest: Digest::unsealed(),
    };
    in_stage(execution, |context| {
        encode(header, None, execution, context, |context, output| {
            emit(&payload, context, output)
        })
    })
}

/// Frame the prepared owner at its reserved position without serializing
/// again: its committed field bytes are spliced into the payload framing, its
/// counted length sizes the frame and its leaves seal the header. The frame is
/// refused unless emission agrees with that count.
pub(crate) fn encode_prepared_frame_for_request(
    position: PatchStreamPosition,
    prepared: &PreparedOriginalCanonicalPayload,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<VerifiedCanonicalCommitFrame, Denial> {
    let header = CanonicalCommitArtifactHeader {
        position,
        commit_id: prepared.envelope().commit.commit_id,
        digest: prepared.at_position(position),
    };
    let length = prepared
        .payload_len(position)
        .ok_or(Denial::FrameSizeOverflow)?;
    in_stage(execution, |context| {
        encode(
            header,
            Some(length),
            execution,
            context,
            |context, mut output| {
                let mut count = 0;
                prepared.emit_payload(position, |input| {
                    append(&mut count, input, context, output.as_deref_mut())
                })?;
                Ok(count)
            },
        )
    })
}

fn in_stage(
    execution: &ExecutionRequest<'_, '_>,
    run: impl FnOnce(&mut MapKernelContext<'_, '_>) -> Result<VerifiedCanonicalCommitFrame, Denial>,
) -> Result<VerifiedCanonicalCommitFrame, Denial> {
    let mut run = Some(run);
    let mut answer = None;
    let handoff = optional_stage(
        execution,
        |context, _| {
            answer = run.take().map(|run| run(context));
        },
        |_| 0,
    );
    match handoff {
        Ok(()) => answer.expect("completed artifact stage ran its callback"),
        Err(cause) => match answer {
            Some(Err(cause)) => Err(cause),
            _ => Err(Denial::Request(cause)),
        },
    }
}

/// `prepared_length` and a sealed `header` come from a prepared owner; an
/// unsealed header with no length is counted and hashed here.
fn encode(
    header: CanonicalCommitArtifactHeader,
    prepared_length: Option<usize>,
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
    mut emit: impl FnMut(
        &mut MapKernelContext<'_, '_>,
        Option<&mut ExecutionRequestArrayBuilder<'_, '_, u8>>,
    ) -> Result<usize, Denial>,
) -> Result<VerifiedCanonicalCommitFrame, Denial> {
    let length = match prepared_length {
        Some(length) => length,
        None => emit(context, None)?,
    };
    let total = HEADER_LEN
        .checked_add(length)
        .ok_or(Denial::FrameSizeOverflow)?;
    if total > MAXIMUM_ARTIFACT_BYTES {
        return Err(Denial::SizeLimit {
            observed: total,
            maximum: MAXIMUM_ARTIFACT_BYTES,
        });
    }
    let mut bytes =
        ExecutionRequestArrayBuilder::<u8>::allocate(*execution, total).map_err(allocation)?;
    checkpoint(context, HEADER_LEN as u64).map_err(|cause| Denial::Request(cause.into()))?;
    bytes
        .extend_from_slice(&header.emit(length as u64))
        .map_err(allocation)?;
    let emitted = emit(context, Some(&mut bytes))?;
    if emitted != length || bytes.len() != total {
        return Err(Denial::CountEmissionMismatch {
            counted: length,
            emitted,
        });
    }
    let header = match prepared_length {
        Some(_) => header,
        None => {
            let digest = Digest::of_payload_for_request(
                header.position.0,
                header.commit_id.0,
                &bytes.elements()[HEADER_LEN..],
                context,
            )
            .map_err(encode_digest)?;
            for (index, byte) in digest.as_bytes().iter().enumerate() {
                bytes
                    .replace_initialized(DIGEST_OFFSET + index, *byte)
                    .map_err(allocation)?;
            }
            CanonicalCommitArtifactHeader { digest, ..header }
        }
    };
    checkpoint(context, 0).map_err(|cause| Denial::Request(cause.into()))?;
    let logical = bytes.seal().map_err(allocation)?.into_immutable_bytes();
    Ok(VerifiedCanonicalCommitFrame {
        bytes: code(logical, &header, execution, context)?,
        header,
    })
}

/// Store the canonical dedup coding when it is strictly smaller. The header
/// keeps the logical digest; the coding is funded by this same request.
fn code(
    frame: ExecutionImmutableBytes,
    header: &CanonicalCommitArtifactHeader,
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<ExecutionImmutableBytes, Denial> {
    let logical = &frame.bytes()[HEADER_LEN..];
    let scratch = plan_scratch_bytes(logical.len()).ok_or(Denial::FrameSizeOverflow)?;
    let _scratch = execution
        .reserve_retained_memory_in_stage(context, scratch)
        .map_err(|cause| Denial::Request(cause.into()))?;
    let Some(plan) = DedupPlan::build(logical, |bytes| {
        checkpoint(context, bytes).map_err(|cause| Denial::Request(cause.into()))
    })?
    else {
        return Ok(frame);
    };
    let seal = plan_seal(&plan, logical, header, |bytes| {
        checkpoint(context, bytes).map_err(|cause| Denial::Request(cause.into()))
    })?;
    let payload_len = plan.payload_len();
    let mut coded =
        ExecutionRequestArrayBuilder::<u8>::allocate(*execution, HEADER_LEN + payload_len)
            .map_err(allocation)?;
    coded
        .extend_from_slice(&header.emit(payload_len as u64))
        .map_err(allocation)?;
    emit_coded_payload(&plan, logical, &seal, |bytes| {
        checkpoint(context, bytes.len() as u64).map_err(|cause| Denial::Request(cause.into()))?;
        coded.extend_from_slice(bytes).map_err(allocation)
    })?;
    Ok(coded.seal().map_err(allocation)?.into_immutable_bytes())
}

fn emit(
    payload: &ArtifactPayloadRef<'_>,
    context: &mut MapKernelContext<'_, '_>,
    mut output: Option<&mut ExecutionRequestArrayBuilder<'_, '_, u8>>,
) -> Result<usize, Denial> {
    let mut count = 0_usize;
    named_to(
        payload,
        |input| append(&mut count, input, context, output.as_deref_mut()),
        |error| Denial::PayloadEncoding {
            detail: error.to_string(),
        },
    )?;
    Ok(count)
}

/// Count `input` against the frame limit, charging and copying it in chunks.
fn append(
    count: &mut usize,
    input: &[u8],
    context: &mut MapKernelContext<'_, '_>,
    mut output: Option<&mut ExecutionRequestArrayBuilder<'_, '_, u8>>,
) -> Result<(), Denial> {
    *count = count
        .checked_add(input.len())
        .ok_or(Denial::FrameSizeOverflow)?;
    let total = count
        .checked_add(HEADER_LEN)
        .ok_or(Denial::FrameSizeOverflow)?;
    if total > MAXIMUM_ARTIFACT_BYTES {
        return Err(Denial::SizeLimit {
            observed: total,
            maximum: MAXIMUM_ARTIFACT_BYTES,
        });
    }
    for chunk in input.chunks(4096) {
        checkpoint(context, chunk.len() as u64).map_err(|cause| Denial::Request(cause.into()))?;
        if let Some(output) = &mut output {
            output.extend_from_slice(chunk).map_err(allocation)?;
        }
    }
    Ok(())
}

fn allocation(cause: ExecutionRequestArrayDenial) -> Denial {
    match cause {
        ExecutionRequestArrayDenial::Request(cause) => Denial::Request(cause.into()),
        ExecutionRequestArrayDenial::Allocation(cause) => Denial::Allocation(cause),
    }
}

fn encode_digest(
    cause: contracts::durability::canonical_commit_artifact::payload_digest::RequestDigestDenial,
) -> Denial {
    match cause {
        contracts::durability::canonical_commit_artifact::payload_digest::RequestDigestDenial::Inner(cause) => Denial::PayloadEncoding {
            detail: cause.to_string(),
        },
        contracts::durability::canonical_commit_artifact::payload_digest::RequestDigestDenial::Request(cause) => Denial::Request(cause),
    }
}
