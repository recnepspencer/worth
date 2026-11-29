//! A public fixture mutation inserts the native authored applicability relation.

use super::operation_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_decl::facade::{worth_query_operation_links, worth_query_operation_reads};
pub use worth_query_host::facade::application_entry::{
    WorthQueryApplicationMutationOutcome, WorthQueryApplicationRequestExt,
    WorthQueryApplicationRequestMutationDenial,
};
pub use worth_query_host::facade::declaration::application_operation::{
    ApplicationMutationBinding, ApplicationMutationFieldScope, ApplicationMutationIntent,
    NoApplicationMutationOutputs, NoApplicationMutationSource,
};
pub use worth_query_host::facade::declaration::application_schema::{
    ApplicationPrincipalBindingRef, ApplicationRelationCardinality, ApplicationRelationIntegrity,
    ApplicationSchemaDeclarationBuilder, EqualityPredicate, NoApplicationUnit, ReadOnly,
    U64ApplicationValueBinding,
};
pub use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget,
};
pub use worth_query_host::facade::product::WorthQueryProductBranch;
pub use worth_query_host::facade::{worth_query_operation, worth_query_structured_value_binding};

pub use super::super::host::DocumentWorkflowRuntime;
pub use super::super::operator_identity::{authenticate_operator, request_scope};
pub use super::super::retention_entry::{DOCUMENT_IDENTITY, RELATED_DOCUMENT_IDENTITY};
pub use super::super::schema::{
    Document, DocumentFacts, DocumentIdentityField, DocumentPrincipalBinding,
    DocumentRetentionSchema, ExternalMapping, Principal,
};

#[path = "review_requirement/unlink.rs"]
pub mod unlink;
pub use unlink::{
    unlink_review_requirement, unlink_review_requirement_on, UnlinkReviewRequirementBinding,
    UnlinkReviewRequirementHandler,
};

pub struct ReviewRequired;
impl worth_query_decl::facade::application_schema::fragment::Relation for ReviewRequired {
    const NAME: &'static str = "ReviewRequired";
    type To = Document;
    const CARDINALITY: ApplicationRelationCardinality =
        ApplicationRelationCardinality::new(None, Some(1), None, None, None, Some(1));
}
impl ReviewRequired {
    pub fn reference() -> worth_query_decl::facade::application_schema::ApplicationRelationRef<
        DocumentRetentionSchema,
        Self,
        Document,
        Document,
    > {
        worth_query_decl::facade::application_schema::fragment::relation(
            super::super::schema::RetentionModel,
            Document,
            Self,
        )
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct ReviewRequirementInput {
    pub resource: String,
    pub related: String,
}
worth_query_structured_value_binding!(pub ReviewRequirementInputBinding for ReviewRequirementInput {
    identity: "worth.query.certification.review-requirement-input.v1"
});
worth_query_operation!(pub LinkReviewRequirement for DocumentRetentionSchema, input ReviewRequirementInputBinding);
impl worth_query_decl::facade::application_schema::OperationRequiresAbility<LinkReviewRequirement>
    for operation_authorization::ManageOwnedDocument
{
}

worth_query_operation_links!(LinkReviewRequirement => [ReviewRequired]);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewRequirementLinked;
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReviewRequirementDenial {
    RelationMismatch,
}
worth_query_structured_value_binding!(pub ReviewRequirementLinkedBinding for ReviewRequirementLinked {
    identity: "worth.query.certification.review-requirement-linked.v1"
});
worth_query_structured_value_binding!(pub ReviewRequirementDenialBinding for ReviewRequirementDenial {
    identity: "worth.query.certification.review-requirement-denial.v1"
});

pub struct ReviewRequirementBinding;
pub type ReviewRequirementScope = ApplicationMutationFieldScope<DocumentIdentityField>;
pub struct ReviewRequirementTargets {
    pub resource: WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
    pub related: WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
}

impl ApplicationMutationBinding<DocumentRetentionSchema> for ReviewRequirementBinding {
    type Input = ReviewRequirementInput;
    type InputBinding = ReviewRequirementInputBinding;
    type Result = ReviewRequirementLinked;
    type ResultBinding = ReviewRequirementLinkedBinding;
    type IdempotencyKey = u64;
    type Operation = LinkReviewRequirement;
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

    const IDENTITY: &'static str = "worth.query.certification.review-requirement-binding.v1";
    const HANDLER_IDENTITY: &'static str =
        "worth.query.certification.review-requirement-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.certification.review-requirement-command.v1";

    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            super::super::schema::RetentionModel,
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
pub struct ReviewRequirementIntent {
    pub input: ReviewRequirementInput,
}
impl ApplicationMutationIntent<DocumentRetentionSchema> for ReviewRequirementIntent {
    type Binding = ReviewRequirementBinding;
    fn input(&self) -> &ReviewRequirementInput {
        &self.input
    }
    fn scope_binding(&self) -> ReviewRequirementScope {
        ReviewRequirementScope::new(
            select_field::<_, _, _, String, _, _>(
                super::super::schema::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.input.resource.clone(),
        )
    }
}

pub struct ReviewRequirementHandler;
impl OperationHandler<DocumentRetentionSchema, ReviewRequirementBinding>
    for ReviewRequirementHandler
{
    fn decide(
        &self,
        input: &ReviewRequirementInput,
        reader: &mut DecisionReader<'_, '_, '_, DocumentRetentionSchema, ReviewRequirementBinding>,
    ) -> Result<ReviewRequirementTargets, HandlerFailure<ReviewRequirementDenial>> {
        let resource = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                super::super::schema::RetentionModel,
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
                super::super::schema::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            input.related.clone(),
        ) {
            Ok(value) => value,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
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
        writer: &mut CandidateWriter<'_, DocumentRetentionSchema, ReviewRequirementBinding>,
    ) -> Result<ReviewRequirementLinked, HandlerFailure<ReviewRequirementDenial>> {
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
        match writer.link(
            ReviewRequired::reference(),
            "review-required",
            &resource,
            &related,
        ) {
            Ok(()) => Ok(ReviewRequirementLinked),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema>,
) -> ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema> {
    let schema = schema
        .operation(
            LinkReviewRequirement::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(LinkReviewRequirement::reference(), 32)
        .operation_read_field(
            LinkReviewRequirement::reference(),
            select_field::<_, _, _, String, _, _>(
                super::super::schema::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
        )
        .operation_link(
            LinkReviewRequirement::reference(),
            ReviewRequired::reference(),
        )
        .operation_requires_ability(
            LinkReviewRequirement::reference(),
            operation_authorization::owner_ability(),
        )
        .application_mutation_binding::<ReviewRequirementBinding>();
    unlink::declare(schema)
}

pub fn link_review_requirement(
    application: &DocumentWorkflowRuntime<
        impl worth_query_host::facade::declaration::application_program::ApplicationProgramDefinition<
            super::super::schema::DocumentRetentionSchema,
        >,
    >,
    idempotency: u64,
) -> Result<
    WorthQueryApplicationMutationOutcome<ReviewRequirementDenial, ReviewRequirementLinked>,
    WorthQueryApplicationRequestMutationDenial,
> {
    link_review_requirement_on(
        application,
        application.runtime().current_world(),
        idempotency,
    )
}

/// Issues the same mutation on one exact World product occurrence.
pub fn link_review_requirement_on(
    application: &DocumentWorkflowRuntime<
        impl worth_query_host::facade::declaration::application_program::ApplicationProgramDefinition<
            super::super::schema::DocumentRetentionSchema,
        >,
    >,
    branch: WorthQueryProductBranch,
    idempotency: u64,
) -> Result<
    WorthQueryApplicationMutationOutcome<ReviewRequirementDenial, ReviewRequirementLinked>,
    WorthQueryApplicationRequestMutationDenial,
> {
    let runtime = application.runtime();
    let scope = request_scope();
    let principal = authenticate_operator(runtime.installed_schema(), &scope);
    runtime
        .request(&principal, &scope)
        .on_branch(branch)
        .advanced()
        .mutate(ReviewRequirementIntent {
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
