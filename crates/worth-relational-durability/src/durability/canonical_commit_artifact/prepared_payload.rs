//! Prepared DATA commitment retains the exact immutable producer envelope.
use branch::history::commit::original_payload::RelationalOriginalRootCommitEvidence;
use branch::history::commit::payload_commitment::writer::in_context;
use branch::history::data::canonical_commit_envelope::authoritative_artifact_encoding::AuthoritativeArtifactEnvelopeRef;
use branch::history::data::canonical_commit_envelope::CanonicalCommitEnvelope;
use contracts::durability::artifact_payload_emission::funded::{
    hash_polled, FundedBytes, FundedEmissionDenial, FundedWriter,
};
use contracts::durability::artifact_payload_emission::staged::StagedWrite;
use contracts::durability::canonical_commit_artifact::payload_digest::{
    RelationalCanonicalCommitArtifactDigest as Digest,
    RelationalCanonicalCommitArtifactDigestOwnerPort as _,
};
use contracts::durability::data::recovery_errors::{DurabilityError, RecoveryFailureClass};
use contracts::durability::data::recovery_stop::RelationalRecoveryStop;
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use sha2::{Digest as _, Sha256};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_relational_branch::internal_port as branch;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeOwnerPort as _;
use worth_relational_contracts::internal_port as contracts;

pub struct PreparedOriginalCanonicalPayload {
    envelope: Arc<CanonicalCommitEnvelope>,
    canonical_leaf: CanonicalDigestId,
    inputs_leaf: CanonicalDigestId,
    /// The exact encoded `canonical` then `original_inputs` field values the
    /// two leaves commit. Each frame splices these bytes instead of running
    /// another serializer pass over the envelope.
    fields: FundedBytes,
    canonical_len: usize,
}
impl PreparedOriginalCanonicalPayload {
    /// `original` is the prepared root's evidence for this same `envelope`:
    /// its tuple already encoded every value the `canonical` field shares, so
    /// those bytes are spliced rather than serialized a second time.
    pub fn capture(
        original: &RelationalOriginalRootCommitEvidence,
        envelope: Arc<CanonicalCommitEnvelope>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, RelationalRecoveryStop> {
        if !Arc::ptr_eq(original.envelope(), &envelope) {
            return Err(DurabilityError::new(
                RecoveryFailureClass::CorruptCanonicalArtifact,
                "prepared root evidence does not own the publication envelope",
            )
            .into());
        }
        Self::capture_with(envelope, request, Some(original))
    }

    /// Checkpoint members carry no prepared root evidence, so their
    /// `canonical` field is serialized from the envelope.
    pub fn capture_checkpoint_member(
        envelope: Arc<CanonicalCommitEnvelope>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, RelationalRecoveryStop> {
        Self::capture_with(envelope, request, None)
    }

    fn capture_with(
        envelope: Arc<CanonicalCommitEnvelope>,
        request: &ExecutionRequest<'_, '_>,
        original: Option<&RelationalOriginalRootCommitEvidence>,
    ) -> Result<Self, RelationalRecoveryStop> {
        let (fields, canonical_len, canonical_leaf, inputs_leaf) =
            in_context(request, |context| {
                if original.is_some() {
                    envelope
                        .schema_authority
                        .authored_artifact_schema_wire(request, context)?;
                }
                let memory = request
                    .reserve_retained_memory_in_stage(context, 0)
                    .map_err(|cause| RelationalRecoveryStop::Request(cause.into()))?;
                envelope.seal_recorded_original_inputs();
                let mut writer = FundedWriter::new(memory, context);
                let canonical = {
                    let mut staged = StagedWrite::new(&mut writer);
                    let encoded = match original {
                        Some(original) => original.write_authoritative_artifact(&mut staged),
                        None => rmp_serde::encode::write_named(
                            &mut staged,
                            &AuthoritativeArtifactEnvelopeRef::new(&envelope),
                        ),
                    };
                    match encoded {
                        Ok(()) => staged.finish().map_err(drop),
                        Err(_) => Err(()),
                    }
                };
                let canonical_len = writer.len();
                let encoded = canonical
                    .and_then(|()| write_value(&mut writer, &envelope.recorded_original_inputs()));
                let fields = match encoded {
                    Ok(()) => writer.finish_unshrunk().map_err(emission_stop)?,
                    Err(()) => {
                        return Err(match writer.into_refusal() {
                            Some(cause) => emission_stop(cause),
                            None => DurabilityError::new(
                                RecoveryFailureClass::CorruptCanonicalArtifact,
                                "canonical commitment serializer refused admitted DATA",
                            )
                            .into(),
                        });
                    }
                };
                let (canonical, inputs) = fields.bytes().split_at(canonical_len);
                let canonical_leaf = CanonicalDigestId::new(
                    hash_polled(canonical, context)
                        .map_err(|stop| RelationalRecoveryStop::Request(stop.into()))?,
                );
                let inputs_leaf = CanonicalDigestId::new(
                    hash_polled(inputs, context)
                        .map_err(|stop| RelationalRecoveryStop::Request(stop.into()))?,
                );
                Ok((fields, canonical_len, canonical_leaf, inputs_leaf))
            })?;
        Ok(Self {
            canonical_leaf,
            inputs_leaf,
            envelope,
            fields,
            canonical_len,
        })
    }
    pub fn envelope(&self) -> &Arc<CanonicalCommitEnvelope> {
        &self.envelope
    }
    /// Only the newly reserved scalar position is unknown during preparation.
    /// This fixed-size combination is DATA, never performed/source admission.
    pub(super) fn at_position(&self, position: PatchStreamPosition) -> Digest {
        let (bytes, length) = encoded_position(position);
        Digest::from_leaves(
            position.0,
            self.envelope.commit.commit_id.0,
            Sha256::digest(&bytes[..length]).into(),
            *self.canonical_leaf.bytes(),
            *self.inputs_leaf.bytes(),
        )
    }
    /// The exact logical payload length of this envelope's frame at `position`.
    pub(super) fn payload_len(&self, position: PatchStreamPosition) -> Option<usize> {
        super::payload_wire::FIELD_FRAMING_LEN
            .checked_add(encoded_position(position).1)?
            .checked_add(self.fields.bytes().len())
    }
    /// Lend the logical payload in emission order. Each slice starts and ends
    /// on a MessagePack token boundary, so normalization can scan the same
    /// token stream directly without assembling an intermediate frame.
    pub(super) fn with_payload<R>(
        &self,
        position: PatchStreamPosition,
        read: impl FnOnce(&[&[u8]]) -> R,
    ) -> R {
        let (bytes, length) = encoded_position(position);
        let (canonical, inputs) = self.fields.bytes().split_at(self.canonical_len);
        read(&super::payload_wire::framed_payload(
            &bytes[..length],
            canonical,
            inputs,
        ))
    }
}

fn write_value(
    writer: &mut FundedWriter<'_, '_, '_>,
    value: &impl serde::Serialize,
) -> Result<(), ()> {
    let mut staged = StagedWrite::new(writer);
    match rmp_serde::encode::write_named(&mut staged, value) {
        Ok(()) => staged.finish().map_err(drop),
        Err(_) => Err(()),
    }
}

fn emission_stop(cause: FundedEmissionDenial) -> RelationalRecoveryStop {
    use contracts::execution::denial_cause::RelationalExecutionDenialCause as Cause;
    match cause {
        FundedEmissionDenial::Request(stop) => RelationalRecoveryStop::Request(stop.into()),
        FundedEmissionDenial::LayoutOverflow => {
            RelationalRecoveryStop::Request(Cause::ChargedBytesOverflow)
        }
        FundedEmissionDenial::AllocationFailed => {
            RelationalRecoveryStop::Request(Cause::AllocationFailed)
        }
        FundedEmissionDenial::Backing(cause) => match cause.classify() {
            worth_execution::ExecutionAllocationDenialClass::Request(stop) => {
                RelationalRecoveryStop::Request(stop.into())
            }
            worth_execution::ExecutionAllocationDenialClass::Physical(_) => {
                RelationalRecoveryStop::Allocation(cause)
            }
        },
    }
}

fn encoded_position(position: PatchStreamPosition) -> ([u8; 9], usize) {
    let mut bytes = [0u8; 9];
    let mut cursor = std::io::Cursor::new(bytes.as_mut_slice());
    rmp_serde::encode::write_named(&mut cursor, &position)
        .expect(/* Proof: PatchStreamPosition serializes its single u64. MessagePack's largest u64 representation occupies nine bytes, and Cursor over that exact mutable slice has no other failure source. */ "a scalar u64 always fits its fixed nine-byte MessagePack buffer");
    let length = cursor.position() as usize;
    (bytes, length)
}
