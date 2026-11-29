//! Business admission and typed emission for the actual archive request.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
static DECISIONS: AtomicUsize = AtomicUsize::new(0);
static CANDIDATES: AtomicUsize = AtomicUsize::new(0);
pub(super) fn invocation_counts() -> [usize; 2] {
    [
        DECISIONS.load(Ordering::Relaxed),
        CANDIDATES.load(Ordering::Relaxed),
    ]
}
pub(super) struct ArchiveHandler;
impl OperationHandler<DocumentRetentionSchema, ArchiveBinding> for ArchiveHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        use WorthQueryOperationDurableCapability::*;
        Some(&[
            ExternalEmission,
            ExternalDispatch,
            InboundCompletion,
            WorkflowExecution,
        ])
    }

    fn decide(
        &self,
        input: &SetRetentionInput,
        reader: &mut DecisionReader<'_, '_, '_, DocumentRetentionSchema, ArchiveBinding>,
    ) -> Result<
        <ArchiveBinding as ApplicationMutationBinding<DocumentRetentionSchema>>::Decision,
        HandlerFailure<SetRetentionDenial>,
    > {
        DECISIONS.fetch_add(1, Ordering::Relaxed);
        let target = (|| {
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
            reader.mutation_target(&document)
        })();
        match target {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        input: &SetRetentionInput,
        _: <ArchiveBinding as ApplicationMutationBinding<DocumentRetentionSchema>>::Decision,
        writer: &mut CandidateWriter<'_, DocumentRetentionSchema, ArchiveBinding>,
    ) -> Result<ArchiveRequested, HandlerFailure<SetRetentionDenial>> {
        CANDIDATES.fetch_add(1, Ordering::Relaxed);
        match writer.emit_external(ArchiveEffect::reference(), input.clone()) {
            Ok(()) => Ok(ArchiveRequested {
                retention_days: input.retention_days,
            }),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
