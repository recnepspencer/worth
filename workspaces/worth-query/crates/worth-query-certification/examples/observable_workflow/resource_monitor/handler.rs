//! The operation really writes the field whose original preimage it retains.
use super::declaration::{MonitorBinding, MonitorInput};
use crate::document_retention_model::{
    retention_entry::{DocumentRetentionWritten, SetRetentionDenial},
    schema::*,
};
use worth_query_host::facade::primary_graph::*;

pub struct Handler;
impl OperationHandler<DocumentRetentionSchema, MonitorBinding> for Handler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        use WorthQueryOperationDurableCapability::*;
        Some(&[
            RelationalMutation,
            ExternalEmission,
            ExternalDispatch,
            RecoveryCustody,
            RetainedCorrectionMaterial,
        ])
    }

    fn decide(
        &self,
        input: &MonitorInput,
        reader: &mut DecisionReader<'_, '_, '_, DocumentRetentionSchema, MonitorBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        HandlerFailure<SetRetentionDenial>,
    > {
        let mut observe = || {
            let document = reader.resolve_entity(
                DocumentIdentityField::at("DocumentIdentityField"),
                input.identity.clone(),
            )?;
            reader.field(
                &document,
                DocumentRetentionField::at("DocumentRetentionField"),
            )?;
            reader.mutation_target(&document)
        };
        match observe() {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &MonitorInput,
        target: WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        writer: &mut CandidateWriter<'_, DocumentRetentionSchema, MonitorBinding>,
    ) -> Result<DocumentRetentionWritten, HandlerFailure<SetRetentionDenial>> {
        let mut apply = || -> Result<(), HandlerExecutionDenial> {
            let document = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &document,
                    DocumentRetentionField::at("DocumentRetentionField"),
                    input.retention_days,
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .emit_external(
                    crate::effect::ArchiveEffect::reference(),
                    SetRetentionInput {
                        identity: input.identity.clone(),
                        retention_days: input.retention_days,
                    },
                )
                .map_err(HandlerExecutionDenial::new)
        };
        match apply() {
            Ok(()) => Ok(DocumentRetentionWritten {
                retention_days: input.retention_days,
            }),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
