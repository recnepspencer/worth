//! Separate ordinary assessment action; the existing conditional operation stays exclusive.
use super::super::workflow::operation_authorization;
pub use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;

worth_query_operation!(pub PublishOrdinaryRetentionAssessment for DocumentRetentionSchema, input RetentionAssessmentInputBinding);
impl
    worth_query_decl::facade::application_schema::OperationRequiresAbility<
        PublishOrdinaryRetentionAssessment,
    > for operation_authorization::ManageOwnedDocument
{
}
worth_query_operation_reads!(PublishOrdinaryRetentionAssessment => [Document]);

pub struct OrdinaryRetentionAssessmentBinding;
impl ApplicationMutationBinding<DocumentRetentionSchema> for OrdinaryRetentionAssessmentBinding {
    type Input = RetentionAssessmentInput;
    type InputBinding = RetentionAssessmentInputBinding;
    type Result = RetentionAssessmentPublished;
    type ResultBinding = RetentionAssessmentPublishedBinding;
    type IdempotencyKey = u64;
    type Operation = PublishOrdinaryRetentionAssessment;
    type Decision = WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>;
    type Denial = RetentionAssessmentDenial;
    type DenialBinding = RetentionAssessmentDenialBinding;
    type Output = RetentionAssessmentOutputs;
    type ScopeBinding = RetentionAssessmentScope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<DocumentRetentionQuery>;

    const IDENTITY: &'static str =
        "worth.query.certification.ordinary-retention-assessment.binding.v1";
    const HANDLER_IDENTITY: &'static str =
        "worth.query.certification.ordinary-retention-assessment.handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.certification.ordinary-retention-assessment.command.v1";

    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            crate::facade::document_retention_model::record_history::RetentionModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        )
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DocumentRetentionSchema,
        DocumentPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DocumentPrincipalBinding::reference()
    }
}

#[derive(Clone)]
pub struct OrdinaryRetentionAssessmentIntent(pub RetentionAssessmentInput);
impl ApplicationMutationIntent<DocumentRetentionSchema> for OrdinaryRetentionAssessmentIntent {
    type Binding = OrdinaryRetentionAssessmentBinding;
    fn input(&self) -> &RetentionAssessmentInput {
        &self.0
    }
    fn scope_binding(&self) -> RetentionAssessmentScope {
        RetentionAssessmentScope::new(
            select_field::<_, _, _, String, _, _>(
                crate::facade::document_retention_model::record_history::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.0.identity.clone(),
        )
    }
}

pub struct OrdinaryRetentionAssessmentHandler;

impl OperationHandler<DocumentRetentionSchema, OrdinaryRetentionAssessmentBinding>
    for OrdinaryRetentionAssessmentHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &RetentionAssessmentInput,
        reader: &mut DecisionReader<
            '_,
            '_,
            '_,
            DocumentRetentionSchema,
            OrdinaryRetentionAssessmentBinding,
        >,
    ) -> Result<
        WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        HandlerFailure<RetentionAssessmentDenial>,
    > {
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
            Ok(Some(retention_days)) if retention_days == input.retention_days => {}
            Ok(_) => {
                return Err(HandlerFailure::Domain(
                    RetentionAssessmentDenial::SourceChanged,
                ))
            }
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&document) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }

    fn build_candidate(
        &self,
        input: &RetentionAssessmentInput,
        target: WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        writer: &mut CandidateWriter<
            '_,
            DocumentRetentionSchema,
            OrdinaryRetentionAssessmentBinding,
        >,
    ) -> Result<RetentionAssessmentPublished, HandlerFailure<RetentionAssessmentDenial>> {
        let document = match writer.projected_entity(&target) {
            Ok(document) => document,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        if let Err(error) = writer.preserve_output::<AssessmentOutput>(&document) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            )));
        }
        Ok(RetentionAssessmentPublished {
            retention_days: input.retention_days,
        })
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema>,
) -> ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema> {
    schema
        .operation(
            PublishOrdinaryRetentionAssessment::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(PublishOrdinaryRetentionAssessment::reference(), 8)
        .operation_read_field(
            PublishOrdinaryRetentionAssessment::reference(),
            select_field::<_, _, _, String, _, _>(
                crate::facade::document_retention_model::record_history::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
        )
        .operation_read_field(
            PublishOrdinaryRetentionAssessment::reference(),
            select_field::<_, _, _, u64, _, _>(
                crate::facade::document_retention_model::record_history::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentRetentionField",
            ),
        )
        .operation_requires_ability(
            PublishOrdinaryRetentionAssessment::reference(),
            operation_authorization::owner_ability(),
        )
        .application_mutation_binding::<OrdinaryRetentionAssessmentBinding>()
}
