//! Share an original canonical envelope with its exact encoded payload and funding.
use crate::branch::retained_allocation::reserve_arc_memory;
use crate::branch::root_capture_denial::RelationalBranchRootCaptureDenial as Denial;
use crate::history::data::canonical_commit_envelope::payload_encoding::field_splice::PayloadFieldSpans;
use crate::history::data::CanonicalCommitEnvelope;
use std::sync::Arc;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_relational_contracts::internal_port::durability::artifact_payload_emission::funded::{
    hash_polled_observed, FundedBytes, FundedEmissionDenial, FundedWriter,
};
use worth_relational_contracts::internal_port::durability::artifact_payload_emission::staged::StagedWrite;

#[derive(Debug)]
pub struct RelationalOriginalRootCommitEvidence {
    envelope: Arc<CanonicalCommitEnvelope>,
    // Every clone shares this exact complete owner and its payload funding.
    payload: FundedBytes,
    payload_digest: [u8; 32],
    // Where each value the Authoritative artifact map shares sits in `payload`.
    field_spans: PayloadFieldSpans,
    _memory: Option<ExecutionMemoryReservation>,
}

impl RelationalOriginalRootCommitEvidence {
    pub fn envelope(&self) -> &Arc<CanonicalCommitEnvelope> {
        &self.envelope
    }
    pub fn payload(&self) -> &[u8] {
        self.payload.bytes()
    }
    pub fn payload_digest(&self) -> [u8; 32] {
        self.payload_digest
    }
    pub fn payload_storage_bytes(&self) -> u64 {
        self.payload.storage_bytes()
    }
    /// Emit this envelope's Authoritative artifact map without serializing
    /// its shared values again: they are spliced from this payload's tuple.
    pub fn write_authoritative_artifact<W: std::io::Write + ?Sized>(
        &self,
        writer: &mut W,
    ) -> Result<(), rmp_serde::encode::Error> {
        self.envelope.write_authoritative_artifact_spliced(
            self.payload.bytes(),
            &self.field_spans,
            writer,
        )
    }

    pub fn prepare(
        request: &ExecutionRequest<'_, '_>,
        envelope: Arc<CanonicalCommitEnvelope>,
    ) -> Result<Arc<Self>, Denial> {
        let memory = reserve_arc_memory::<Self>(Some(request))?;
        let payload_memory = request
            .reserve_retained_memory(0)
            .map_err(|cause| Denial::Request(cause.into()))?;
        let mut answer = None;
        let scope = request.run_native_with_checkpoint(|context| {
            let mut writer = FundedWriter::new(payload_memory, context);
            let mut staged = StagedWrite::new(&mut writer);
            let encoded = match envelope.write_authoritative_payload(&mut staged) {
                Ok(field_spans) => staged.finish().map(|()| field_spans).map_err(drop),
                Err(_) => Err(()),
            };
            answer = Some(match encoded {
                Err(()) => Err(match writer.into_refusal() {
                    Some(cause) => emission_denial(cause),
                    None => Denial::CanonicalEnvelopeMismatch,
                }),
                Ok(field_spans) => writer
                    .finish()
                    .map_err(emission_denial)
                    .and_then(|payload| {
                        let payload_digest =
                            hash_polled_observed(payload.bytes(), context, |len| {
                                crate::execution::phase_observation::hash_bytes(
                                    crate::execution::phase_observation::HashPurpose::CommitPayload,
                                    len,
                                );
                            })
                            .map_err(|stop| Denial::Request(stop.into()))?;
                        Ok(Arc::new(Self {
                            envelope,
                            payload_digest,
                            payload,
                            field_spans,
                            _memory: memory,
                        }))
                    }),
            });
        });
        match (scope, answer) {
            (Ok(_), Some(answer)) => answer,
            (
                Err(worth_execution::WorkCeilingDenial::Stopped(
                    worth_execution::MapKernelStop::NestedStopped,
                )),
                Some(Err(cause)),
            ) => Err(cause),
            (Err(cause), _) => Err(Denial::Request(cause.into())),
            (Ok(_), None) => unreachable!("completed Original payload emission"),
        }
    }
}

fn emission_denial(cause: FundedEmissionDenial) -> Denial {
    match cause {
        FundedEmissionDenial::Request(stop) => Denial::Request(stop.into()),
        FundedEmissionDenial::LayoutOverflow => Denial::AllocationLayoutOverflow,
        FundedEmissionDenial::AllocationFailed => Denial::Request(
            crate::execution::denial_cause::RelationalExecutionDenialCause::AllocationFailed,
        ),
        FundedEmissionDenial::Backing(cause) => match cause.classify() {
            worth_execution::ExecutionAllocationDenialClass::Request(stop) => {
                Denial::Request(stop.into())
            }
            worth_execution::ExecutionAllocationDenialClass::Physical(_) => {
                Denial::CanonicalPayloadBacking(cause)
            }
        },
    }
}
