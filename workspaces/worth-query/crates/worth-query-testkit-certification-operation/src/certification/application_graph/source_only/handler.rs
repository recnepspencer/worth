//! A real native document write with receiver-owned independent contact counts.
pub use super::schema::*;
pub use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
pub use worth_query_host::facade::primary_graph::*;
pub struct Contacts {
    observe_retention: bool,
    pub decision: AtomicUsize,
    pub candidate: AtomicUsize,
}
impl Default for Contacts {
    fn default() -> Self {
        Self {
            observe_retention: true,
            decision: AtomicUsize::new(0),
            candidate: AtomicUsize::new(0),
        }
    }
}
impl Contacts {
    pub(super) fn without_retention_observation() -> Self {
        Self {
            observe_retention: false,
            ..Self::default()
        }
    }
    pub fn counts(&self) -> (usize, usize) {
        (
            self.decision.load(Ordering::Relaxed),
            self.candidate.load(Ordering::Relaxed),
        )
    }
}
pub struct RetentionHandler(pub Arc<Contacts>);
impl OperationHandler<SourceOnlyRetentionSchema, SetRetentionBinding> for RetentionHandler {
    fn decide(
        &self,
        input: &SetRetentionInput,
        reader: &mut DecisionReader<'_, '_, '_, SourceOnlyRetentionSchema, SetRetentionBinding>,
    ) -> HandlerResult<
        WorthQueryInvariantMutationTarget<SourceOnlyRetentionSchema, Document>,
        SetRetentionDenial,
    > {
        self.0.decision.fetch_add(1, Ordering::Relaxed);
        let document = match reader.resolve_entity(
            DocumentIdentityField::at("DocumentIdentityField"),
            input.identity.clone(),
        ) {
            Ok(document) => document,
            Err(error) => return HandlerResult::ExecutionDenied(error),
        };
        if let Err(error) = reader.field(
            &document,
            DocumentIdentityField::at("DocumentIdentityField"),
        ) {
            return HandlerResult::ExecutionDenied(error);
        }
        if self.0.observe_retention {
            match reader.field(
                &document,
                DocumentRetentionField::at("DocumentRetentionField"),
            ) {
                Ok(Some(current)) if current == input.retention_days => {
                    return HandlerResult::DomainDenied(SetRetentionDenial::RetentionUnchanged)
                }
                Ok(_) => {}
                Err(error) => return HandlerResult::ExecutionDenied(error),
            }
        }
        match reader.mutation_target(&document) {
            Ok(target) => HandlerResult::Completed(target),
            Err(error) => HandlerResult::ExecutionDenied(error),
        }
    }

    fn build_candidate(
        &self,
        input: &SetRetentionInput,
        target: WorthQueryInvariantMutationTarget<SourceOnlyRetentionSchema, Document>,
        writer: &mut CandidateWriter<'_, SourceOnlyRetentionSchema, SetRetentionBinding>,
    ) -> HandlerResult<DocumentRetentionWritten, SetRetentionDenial> {
        self.0.candidate.fetch_add(1, Ordering::Relaxed);
        let document = match writer.projected_entity(&target) {
            Ok(document) => document,
            Err(error) => {
                return HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(error))
            }
        };
        if let Err(error) = writer.write_field(
            &document,
            DocumentRetentionField::at("DocumentRetentionField"),
            input.retention_days,
        ) {
            return HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(error));
        }
        HandlerResult::Completed(DocumentRetentionWritten {
            retention_days: input.retention_days,
        })
    }
}

impl worth_query_decl::facade::application_schema::OperationWrites<SetRetention> for DocumentRetentionField {}
