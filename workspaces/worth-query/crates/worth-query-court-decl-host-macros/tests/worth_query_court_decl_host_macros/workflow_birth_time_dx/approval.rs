//! The purchase-request effect needs the exact proposal and a second principal.
use worth_query_decl::facade::{
    application_capability::*,
    application_operation::*,
    application_program::{ApplicationActionDelivery, ApplicationSourceCompletion},
    application_schema::*,
    worth_query_capability, worth_query_mutation_binding, worth_query_operation,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDecision;

use super::disclosure::{subject_contract, RequestSubject, RequestSubjectBinding, SubjectAction};
use super::schema::*;

pub(super) const APPROVE: &str = "approve-purchase-request";

worth_query_capability!(pub ApproveCapability in BirthSchema);
worth_query_operation!(
    pub ApproveOp for BirthSchema, input RequestSubjectBinding;
    access {
        read_fields: [CompanyFacts::company_id(), RequestFacts::request_id(), RequestFacts::company_code()];
        writes: [RequestFacts::approved()];
    };
    reads [Request]
);

impl SubjectAction for ApproveCapability {
    const ACTION: &'static str = APPROVE;

    fn recorded_actor() -> ApplicationCapabilityRecordedActorRule {
        ApplicationCapabilityRecordedActorRule::required(
            ApplicationCapabilityRecordedActorRequirement::new(
                ApplicationWorkflowRecordedActorSource::BoundProposal,
                ApplicationWorkflowRecordedRole::Proposer,
                ApplicationRecordedActorComparison::DifferentPrincipal,
            ),
        )
    }
}

fn request_scope(subject: &RequestSubject) -> u64 {
    subject.request
}

worth_query_mutation_binding!(
    pub ApproveBinding for RequestSubject, schema BirthSchema, context Desktop,
    identity "workflow-birth-time.dx.approve-request.binding.v1",
    input RequestSubjectBinding, operation ApproveOp, result UnitApplicationValueBinding,
    decision WorthQueryOperationBodyDecision<BirthSchema, Request>,
    handler identity "workflow-birth-time.dx.approve-request.body.v1",
    admission ApplicationCapabilityAdmission<ApproveCapability>,
    workflow_authority required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::occurrence_only(),
    outputs NoApplicationMutationOutputs,
    scope RequestId, field RequestFacts::request_id(), value request_scope,
);

impl ApplicationCapabilityMutationBinding<BirthSchema> for ApproveBinding {
    type Capability = ApproveCapability;
}

pub struct RequestApproved;
impl ApplicationActionDelivery<BirthSchema, ApproveBinding> for RequestApproved {
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "workflow-birth-time.dx.approve-request.completion.v1";
}

pub(super) fn approve_operation(
) -> ApplicationOperationDefinition<BirthSchema, ApproveOp, RequestSubject> {
    ApproveOp::reference()
        .typed_body()
        .in_scope(Request::reference())
        .assign(RequestFacts::approved(), true)
        .finish_pure_definition()
        .unwrap()
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<BirthSchema>,
) -> ApplicationSchemaDeclarationBuilder<BirthSchema> {
    schema.capability(subject_contract(
        ApproveCapability::reference(),
        ApproveOp::reference(),
    ))
}
