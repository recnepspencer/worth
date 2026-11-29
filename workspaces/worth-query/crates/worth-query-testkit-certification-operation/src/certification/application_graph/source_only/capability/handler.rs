//! A real native document write with receiver-owned independent contact counts.
pub use super::schema::*;
pub use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::{declaration::application_operation::*, primary_graph::*};
#[derive(Default)]
pub struct Contacts {
    pub decision: AtomicUsize,
    pub candidate: AtomicUsize,
    pub resource: Arc<super::resources::ProducerState>,
    pub resource_clock: Arc<super::resources::ClockSource>,
}
impl Contacts {
    pub fn counts(&self) -> (usize, usize) {
        (
            self.decision.load(Ordering::Relaxed),
            self.candidate.load(Ordering::Relaxed),
        )
    }
}
pub struct RetentionHandler(pub Arc<Contacts>);
impl<B> OperationHandler<CapabilitySchema, B> for RetentionHandler
where
    B: ApplicationMutationBinding<
        CapabilitySchema,
        Input = SetRetentionInput,
        Decision = WorthQueryInvariantMutationTarget<CapabilitySchema, Document>,
        Denial = SetRetentionDenial,
        Result = DocumentRetentionWritten,
        Operation = SetRetention,
    >,
{
    fn decide(
        &self,
        input: &SetRetentionInput,
        reader: &mut DecisionReader<'_, '_, '_, CapabilitySchema, B>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<CapabilitySchema, Document>,
        HandlerFailure<SetRetentionDenial>,
    > {
        self.0.decision.fetch_add(1, Ordering::Relaxed);
        let document = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                CapabilityModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            input.identity.clone(),
        ) {
            Ok(document) => document,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        if let Err(error) = reader.field(
            &document,
            select_field::<_, _, _, String, _, _>(
                CapabilityModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
        ) {
            return Err(HandlerFailure::Execution(error));
        }
        match reader.field(
            &document,
            select_field::<_, _, _, u64, _, _>(
                CapabilityModel,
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
        target: WorthQueryInvariantMutationTarget<CapabilitySchema, Document>,
        writer: &mut CandidateWriter<'_, CapabilitySchema, B>,
    ) -> Result<DocumentRetentionWritten, HandlerFailure<SetRetentionDenial>> {
        self.0.candidate.fetch_add(1, Ordering::Relaxed);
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
                CapabilityModel,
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

impl worth_query_decl::facade::application_schema::OperationWrites<SetRetention>
    for DocumentRetentionField
{
}
