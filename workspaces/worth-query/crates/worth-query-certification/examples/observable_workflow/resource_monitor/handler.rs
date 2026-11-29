//! Commits retention and emits the external effect whose recovery the monitor observes.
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
                worth_query_decl::facade::application_schema::fragment::select_field::<
                    _,
                    _,
                    _,
                    String,
                    _,
                    _,
                >(
                    crate::document_retention_model::schema::RetentionModel,
                    crate::document_retention_model::schema::Document,
                    crate::document_retention_model::schema::DocumentFacts,
                    "DocumentIdentityField",
                ),
                input.identity.clone(),
            )?;
            reader.field(
                &document,
                worth_query_decl::facade::application_schema::fragment::select_field::<
                    _,
                    _,
                    _,
                    u64,
                    _,
                    _,
                >(
                    crate::document_retention_model::schema::RetentionModel,
                    crate::document_retention_model::schema::Document,
                    crate::document_retention_model::schema::DocumentFacts,
                    "DocumentRetentionField",
                ),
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
                    worth_query_decl::facade::application_schema::fragment::select_field::<
                        _,
                        _,
                        _,
                        u64,
                        _,
                        _,
                    >(
                        crate::document_retention_model::schema::RetentionModel,
                        crate::document_retention_model::schema::Document,
                        crate::document_retention_model::schema::DocumentFacts,
                        "DocumentRetentionField",
                    ),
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
