//! An operation that hands its effect to an external owner, and who governs the
//! Home's branches.
use super::*;
use worth_foundational::facade::{BoundaryProtocolIdentity, BoundaryProtocolVersion};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    worth_query_ability, worth_query_effect, worth_query_operation, worth_query_operation_emits,
    worth_query_operation_reads, worth_query_policy, worth_query_structured_value_binding,
};
use worth_query_host::facade::{
    branches::BranchAuthorization, eligibility::WorthQueryEligibilityQuestion,
};

worth_query_structured_value_binding!(pub NoticePayload for u64 {
    identity: "durable-workflow.notice-payload.v1"
});
impl ApplicationExternalEffectBinding for NoticePayload {
    const PROTOCOL: ApplicationExternalEffectProtocol = ApplicationExternalEffectProtocol::new(
        BoundaryProtocolIdentity::new("durable-workflow.notice"),
        BoundaryProtocolVersion::new(1),
    );
    const MAX_EXTERNAL_BYTES: u64 = 8;
    fn external_effect_bytes(value: &Self::Value) -> Vec<u8> {
        value.to_be_bytes().to_vec()
    }
}
worth_query_effect!(pub NoticeEffect for Schema, payload NoticePayload);
worth_query_operation!(pub NoticeOperation for Schema, input SetRetentionInputBinding);
worth_query_operation_reads!(NoticeOperation => [Document]);
worth_query_operation_emits!(NoticeOperation => [NoticeEffect]);

worth_query_ability!(pub GovernBranches scoped_to Document, in Schema);
worth_query_policy!(pub GovernancePolicy in Schema);

impl OperationRequiresAbility<NoticeOperation> for GovernBranches {}
impl OperationRequiresAbility<OutputOperation> for GovernBranches {}

fn identified() -> DocumentIdentityField {
    select_field::<_, _, _, String, _, _>(worth_query_testkit_document_retention::facade::document_retention_model::correctable_retention::RetentionModel, worth_query_testkit_document_retention::facade::document_retention_model::assessment_output::Document, worth_query_testkit_document_retention::facade::document_retention_model::assessment_output::DocumentFacts, "DocumentIdentityField")
}

pub fn declare_notice(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let owned = ApplicationAuthorizationPathBuilder::from_principal(principal()).forward(owner());
    schema
        .effect(NoticeEffect::reference())
        .operation(
            NoticeOperation::reference()
                .definition()
                .external_effect(
                    NoticeEffect::reference(),
                    WorthQueryExternalEffectCorrelationFamily::new("durable-workflow-notice")
                        .unwrap(),
                )
                .no_aftermath()
                .finish(),
        )
        .operation_requires_ability(NoticeOperation::reference(), GovernBranches::reference())
        .operation_projection_work_budget(NoticeOperation::reference(), 8)
        .operation_read_field(NoticeOperation::reference(), identified())
        .operation_emit(NoticeOperation::reference(), NoticeEffect::reference())
        .application_mutation_binding::<NoticeBinding>()
        .policy(GovernancePolicy::reference())
        .ability(GovernBranches::reference())
        .ability_policy(
            GovernBranches::reference(),
            GovernancePolicy::reference(),
            [owned.allow(record())],
        )
}

pub struct NoticeBinding;
impl ApplicationMutationBinding<Schema> for NoticeBinding {
    type Input = SetRetentionInput;
    type InputBinding = SetRetentionInputBinding;
    type Result = ();
    type ResultBinding = ResultBinding;
    type IdempotencyKey = u64;
    type Operation = NoticeOperation;
    type Decision = WorthQueryInvariantMutationTarget<Schema, Document>;
    type Denial = WorthQueryOperationBodyDenial;
    type DenialBinding = DenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ApplicationMutationFieldScope<DocumentIdentityField>;
    type PrincipalBinding = Authentication;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "durable-workflow.notice-binding.v1";
    const HANDLER_IDENTITY: &'static str = "durable-workflow.notice-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "durable-workflow.notice-command.v1";
    const WORKFLOW_POSTURE: WorkflowPosture<Schema> =
        WorkflowPosture::guarded(|| ApplicationWorkflowExecutionRequirements::occurrence_only());
    fn scope_field() -> DocumentIdentityField {
        identified()
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        Authentication,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        authentication()
    }
}
impl ApplicationMutationAdmissionBinding<Schema> for NoticeBinding {
    type Admission = ApplicationConventionalAdmission;
}
#[derive(Clone)]
pub struct Notice(pub SetRetentionInput);
impl ApplicationMutationIntent<Schema> for Notice {
    type Binding = NoticeBinding;
    fn input(&self) -> &SetRetentionInput {
        &self.0
    }
    fn scope_binding(&self) -> ApplicationMutationFieldScope<DocumentIdentityField> {
        ApplicationMutationFieldScope::new(identified(), self.0.identity.clone())
    }
}

pub struct NoticeHandler;
impl OperationHandler<Schema, NoticeBinding> for NoticeHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        use WorthQueryOperationDurableCapability::*;
        Some(&[ExternalEmission, ExternalDispatch, WorkflowExecution])
    }
    fn decide(
        &self,
        input: &SetRetentionInput,
        reader: &mut DecisionReader<'_, '_, '_, Schema, NoticeBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<Schema, Document>,
        HandlerFailure<WorthQueryOperationBodyDenial>,
    > {
        let target = reader
            .resolve_entity(identified(), input.identity.clone())
            .and_then(|document| reader.mutation_target(&document));
        target.map_err(HandlerFailure::Execution)
    }
    fn build_candidate(
        &self,
        input: &SetRetentionInput,
        _: WorthQueryInvariantMutationTarget<Schema, Document>,
        writer: &mut CandidateWriter<'_, Schema, NoticeBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let emitted = writer.emit_external(NoticeEffect::reference(), input.retention_days);
        emitted.map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

pub struct BranchContext;
impl ApplicationBindingContext<Schema> for BranchContext {
    type PrincipalBinding = Authentication;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = DenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str = "durable-workflow.branch-command.v1";
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        Authentication,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        authentication()
    }
}
impl worth_query_host::InstallableProgram for Program {
    type Schema = Schema;
    fn branch_authorization() -> Option<BranchAuthorization<Schema>> {
        let governs = || {
            WorthQueryEligibilityQuestion::new(
                BranchContext,
                GovernBranches::reference(),
                identified(),
                document::retention_entry::DOCUMENT_IDENTITY.to_owned(),
            )
        };
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .merging(governs()),
        )
    }
}
