//! Named MessagePack for the immutable schema field of an authored frame.
use super::SchemaAuthoritySnapshot;
use crate::durability::artifact_payload_emission::funded::{FundedEmissionDenial, FundedWriter};
use crate::durability::artifact_payload_emission::staged::StagedWrite;
use crate::durability::data::recovery_errors::{DurabilityError, RecoveryFailureClass};
use crate::durability::data::recovery_stop::RelationalRecoveryStop as Stop;
use crate::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use worth_execution::{ExecutionAllocationDenialClass, ExecutionRequest, MapKernelContext};

impl SchemaAuthoritySnapshot {
    /// Borrow the exact named-MessagePack field value, funded by its first
    /// author. Snapshot parts are private and immutable, including their order.
    pub fn authored_artifact_schema_wire(
        &self,
        request: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<&[u8], Stop> {
        context.poll().map_err(|stop| Stop::Request(stop.into()))?;
        if let Some(bytes) = self.authored_artifact_schema_wire_if_retained() {
            return Ok(bytes);
        }
        let memory = request
            .reserve_retained_memory_in_stage(context, 0)
            .map_err(|stop| Stop::Request(stop.into()))?;
        let mut writer = FundedWriter::new(memory, context);
        let encoded = {
            let mut staged = StagedWrite::new(&mut writer);
            rmp_serde::encode::write_named(&mut staged, self).is_ok() && staged.finish().is_ok()
        };
        if !encoded {
            return Err(match writer.into_refusal() {
                Some(refusal) => emission_stop(refusal),
                None => DurabilityError::new(
                    RecoveryFailureClass::CorruptCanonicalArtifact,
                    "schema authority cannot be emitted as canonical MessagePack",
                )
                .into(),
            });
        }
        let bytes = writer.finish().map_err(emission_stop)?;
        // A concurrent author may have serialized the exact same projection.
        // Its bytes are equivalent and the losing writer releases its funding.
        let _ = self.0.artifact_wire.set(bytes);
        Ok(self
            .authored_artifact_schema_wire_if_retained()
            .expect("the immutable schema field has just been installed"))
    }

    pub fn authored_artifact_schema_wire_if_retained(&self) -> Option<&[u8]> {
        self.0.artifact_wire.get().map(|bytes| bytes.bytes())
    }
}

fn emission_stop(cause: FundedEmissionDenial) -> Stop {
    match cause {
        FundedEmissionDenial::Request(stop) => Stop::Request(stop.into()),
        FundedEmissionDenial::LayoutOverflow => Stop::Request(Cause::ChargedBytesOverflow),
        FundedEmissionDenial::AllocationFailed => Stop::Request(Cause::AllocationFailed),
        FundedEmissionDenial::Backing(cause) => match cause.classify() {
            ExecutionAllocationDenialClass::Request(stop) => Stop::Request(stop.into()),
            ExecutionAllocationDenialClass::Physical(_) => Stop::Allocation(cause),
        },
    }
}
