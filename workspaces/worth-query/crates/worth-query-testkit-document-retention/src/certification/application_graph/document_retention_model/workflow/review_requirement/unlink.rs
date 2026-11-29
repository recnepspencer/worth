//! A real native unlink lets the certification court observe relation ABA.

use super::super::operation_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_decl::facade::{worth_query_operation_reads, worth_query_operation_unlinks};
pub use worth_query_host::facade::worth_query_operation;
pub use worth_query_host::facade::worth_query_structured_value_binding;

pub use super::*;

worth_query_operation!(pub UnlinkReviewRequirement for DocumentRetentionSchema, input ReviewRequirementInputBinding);
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<UnlinkReviewRequirement>
    for operation_authorization::ManageOwnedDocument
{
}
worth_query_operation_reads!(UnlinkReviewRequirement => [ReviewRequired]);
worth_query_operation_unlinks!(UnlinkReviewRequirement => [ReviewRequired]);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewRequirementUnlinked;
worth_query_structured_value_binding!(pub ReviewRequirementUnlinkedBinding for ReviewRequirementUnlinked {
    identity: "worth.query.certification.review-requirement-unlinked.v1"
});

pub struct UnlinkReviewRequirementBinding;
impl ApplicationMutationBinding<DocumentRetentionSchema> for UnlinkReviewRequirementBinding {
    type Input = ReviewRequirementInput;
    type InputBinding = ReviewRequirementInputBinding;
    type Result = ReviewRequirementUnlinked;
    type ResultBinding = ReviewRequirementUnlinkedBinding;
    type IdempotencyKey = u64;
    type Operation = UnlinkReviewRequirement;
    type Decision = ReviewRequirementTargets;
    type Denial = ReviewRequirementDenial;
    type DenialBinding = ReviewRequirementDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ReviewRequirementScope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;

    const IDENTITY: &'static str = "worth.query.certification.review-requirement-unlink-binding.v1";
    const HANDLER_IDENTITY: &'static str =
        "worth.query.certification.review-requirement-unlink-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.certification.review-requirement-unlink-command.v1";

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
pub struct UnlinkReviewRequirementIntent {
    pub input: ReviewRequirementInput,
}
impl ApplicationMutationIntent<DocumentRetentionSchema> for UnlinkReviewRequirementIntent {
    type Binding = UnlinkReviewRequirementBinding;
    fn input(&self) -> &ReviewRequirementInput {
        &self.input
    }
    fn scope_binding(&self) -> ReviewRequirementScope {
        ReviewRequirementScope::new(
            select_field::<_, _, _, String, _, _>(
                crate::facade::document_retention_model::record_history::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.input.resource.clone(),
        )
    }
}

pub struct UnlinkReviewRequirementHandler;
impl OperationHandler<DocumentRetentionSchema, UnlinkReviewRequirementBinding>
    for UnlinkReviewRequirementHandler
{
    fn decide(
        &self,
        input: &ReviewRequirementInput,
        reader: &mut DecisionReader<
            '_,
            '_,
            '_,
            DocumentRetentionSchema,
            UnlinkReviewRequirementBinding,
        >,
    ) -> Result<ReviewRequirementTargets, HandlerFailure<ReviewRequirementDenial>> {
        let resource = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                crate::facade::document_retention_model::record_history::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            input.resource.clone(),
        ) {
            Ok(value) => value,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        let related = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                crate::facade::document_retention_model::record_history::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            input.related.clone(),
        ) {
            Ok(value) => value,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.relations_from(ReviewRequired::reference(), &resource) {
            Ok(relations) if relations.len() == 1 && relations[0].to() == &related => {}
            Ok(_) => {
                return Err(HandlerFailure::Domain(
                    ReviewRequirementDenial::RelationMismatch,
                ))
            }
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        }
        let resource = match reader.mutation_target(&resource) {
            Ok(value) => value,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        let related = match reader.mutation_target(&related) {
            Ok(value) => value,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        Ok(ReviewRequirementTargets { resource, related })
    }

    fn build_candidate(
        &self,
        _: &ReviewRequirementInput,
        decision: ReviewRequirementTargets,
        writer: &mut CandidateWriter<'_, DocumentRetentionSchema, UnlinkReviewRequirementBinding>,
    ) -> Result<ReviewRequirementUnlinked, HandlerFailure<ReviewRequirementDenial>> {
        let resource = match writer.projected_entity(&decision.resource) {
            Ok(value) => value,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        let related = match writer.projected_entity(&decision.related) {
            Ok(value) => value,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        match writer.unlink(ReviewRequired::reference(), &resource, &related) {
            Ok(()) => Ok(ReviewRequirementUnlinked),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema>,
) -> ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema> {
    let operation = UnlinkReviewRequirement::reference();
    schema
        .operation(
            operation
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(operation, 32)
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(
                crate::facade::document_retention_model::record_history::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
        )
        .operation_read_relation(operation, ReviewRequired::reference())
        .operation_unlink(operation, ReviewRequired::reference())
        .operation_requires_ability(
            UnlinkReviewRequirement::reference(),
            operation_authorization::owner_ability(),
        )
        .application_mutation_binding::<UnlinkReviewRequirementBinding>()
}

pub fn unlink_review_requirement(
    application: &DocumentWorkflowRuntime<
        impl worth_query_host::facade::declaration::application_program::ApplicationProgramDefinition<
            super::super::super::schema::DocumentRetentionSchema,
        >,
    >,
    idempotency: u64,
) -> Result<
    WorthQueryApplicationMutationOutcome<ReviewRequirementDenial, ReviewRequirementUnlinked>,
    WorthQueryApplicationRequestMutationDenial,
> {
    unlink_review_requirement_on(
        application,
        application.runtime().current_world(),
        idempotency,
    )
}

/// Issues the same mutation on one exact World product occurrence.
pub fn unlink_review_requirement_on(
    application: &DocumentWorkflowRuntime<
        impl worth_query_host::facade::declaration::application_program::ApplicationProgramDefinition<
            super::super::super::schema::DocumentRetentionSchema,
        >,
    >,
    branch: WorthQueryProductBranch,
    idempotency: u64,
) -> Result<
    WorthQueryApplicationMutationOutcome<ReviewRequirementDenial, ReviewRequirementUnlinked>,
    WorthQueryApplicationRequestMutationDenial,
> {
    let runtime = application.runtime();
    let scope = request_scope();
    let principal = authenticate_operator(runtime.installed_schema(), &scope);
    runtime
        .request(&principal, &scope)
        .on_branch(branch)
        .advanced()
        .mutate(UnlinkReviewRequirementIntent {
            input: ReviewRequirementInput {
                resource: DOCUMENT_IDENTITY.to_owned(),
                related: RELATED_DOCUMENT_IDENTITY.to_owned(),
            },
        })
        .without_source()
        .idempotency(&idempotency)
        .execute_in_program(
            application.program_runtime(),
            worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
        )
}
