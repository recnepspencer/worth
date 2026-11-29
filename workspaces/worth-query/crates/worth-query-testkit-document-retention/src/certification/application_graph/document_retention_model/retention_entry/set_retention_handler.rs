//! Native decision and candidate authoring for the declared retention mutation.
pub use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::HandlerFailure;

#[path = "set_retention_handler/observation.rs"]
mod observation;
pub use observation::RetentionHandlerObservationForTest;

pub struct SetRetentionHandler {
    contacts: Option<std::sync::Arc<observation::Contacts>>,
}

impl Default for SetRetentionHandler {
    fn default() -> Self {
        Self {
            contacts: observation::capture(),
        }
    }
}

impl SetRetentionHandler {
    /// Place a readonly observer during the ordinary synchronous installation.
    /// It is captured once by this receiver, never consulted for runtime decisions.
    pub fn observe_installation_for_test<T>(
        build: impl FnOnce() -> T,
    ) -> (T, RetentionHandlerObservationForTest) {
        observation::install(build)
    }
}

impl OperationHandler<DocumentRetentionSchema, SetRetentionBinding> for SetRetentionHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &SetRetentionInput,
        reader: &mut DecisionReader<'_, '_, '_, DocumentRetentionSchema, SetRetentionBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        HandlerFailure<SetRetentionDenial>,
    > {
        candidate_tracking::record_decision(input.retention_days);
        if let Some(contacts) = &self.contacts {
            contacts.decision();
        }
        let document = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                crate::facade::document_retention_model::record_history::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            input.identity.clone(),
        ) {
            Ok(document) => document,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.field(
            &document,
            select_field::<_, _, _, u64, _, _>(
                crate::facade::document_retention_model::record_history::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentRetentionField",
            ),
        ) {
            Ok(Some(current)) if current == input.retention_days => {
                return Err(HandlerFailure::Domain(
                    SetRetentionDenial::RetentionUnchanged,
                ))
            }
            Ok(_) => {}
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&document) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }

    fn build_candidate(
        &self,
        input: &SetRetentionInput,
        target: WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        writer: &mut CandidateWriter<'_, DocumentRetentionSchema, SetRetentionBinding>,
    ) -> Result<DocumentRetentionWritten, HandlerFailure<SetRetentionDenial>> {
        candidate_tracking::record_candidate(input.retention_days);
        if let Some(contacts) = &self.contacts {
            contacts.candidate();
        }
        let document = match writer.projected_entity(&target) {
            Ok(document) => document,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        if let Err(error) = writer.write_field(
            &document,
            select_field::<_, _, _, u64, _, _>(
                crate::facade::document_retention_model::record_history::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentRetentionField",
            ),
            input.retention_days,
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            )));
        }
        Ok(DocumentRetentionWritten {
            retention_days: input.retention_days,
        })
    }
}
