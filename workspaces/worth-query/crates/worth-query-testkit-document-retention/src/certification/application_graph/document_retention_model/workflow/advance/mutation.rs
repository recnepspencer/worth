use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::declaration::{
    application_operation::{
        ApplicationCapabilityMutationBinding, ApplicationMutationBinding,
        ApplicationMutationFieldScope, ApplicationMutationIntent, NoApplicationMutationOutputs,
        NoApplicationMutationSource,
    },
    application_schema::{
        ApplicationPrincipalBindingRef, ApplicationSchemaDeclarationBuilder, EqualityPredicate,
        NoApplicationUnit, ReadOnly, U64ApplicationValueBinding,
    },
};
pub use worth_query_host::facade::primary_graph::WorthQueryInvariantMutationTarget;
pub use worth_query_host::facade::worth_query_structured_value_binding;

pub use super::super::super::schema::{
    Document, DocumentFacts, DocumentIdentityField, DocumentPrincipalBinding,
    DocumentRetentionSchema, ExternalMapping, Principal,
};
pub use super::declaration::WorkflowAdvanceInputBinding;
pub use super::{
    WorkflowAdvanceCapability, WorkflowAdvanceInput, WorkflowAdvanceOperation,
    WorkflowApprovalCapability,
};

#[derive(Clone, Debug)]
pub struct WorkflowAdvanceIntent {
    pub input: WorkflowAdvanceInput,
}

#[derive(Clone, Debug)]
pub struct WorkflowApprovalIntent {
    pub input: WorkflowAdvanceInput,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowAdvanceAccepted;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkflowAdvanceDenial {}

worth_query_structured_value_binding!(pub WorkflowAdvanceAcceptedBinding for WorkflowAdvanceAccepted {
    identity: "worth.query.certification.workflow-advance-accepted.v1"
});
worth_query_structured_value_binding!(pub WorkflowAdvanceDenialBinding for WorkflowAdvanceDenial {
    identity: "worth.query.certification.workflow-advance-denial.v1"
});

pub struct WorkflowAdvanceBinding;
pub struct WorkflowApprovalBinding;

pub type WorkflowAdvanceScope = ApplicationMutationFieldScope<DocumentIdentityField>;

impl ApplicationMutationBinding<DocumentRetentionSchema> for WorkflowAdvanceBinding {
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        DocumentRetentionSchema,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::Control;

    type Input = WorkflowAdvanceInput;
    type InputBinding = WorkflowAdvanceInputBinding;
    type Result = WorkflowAdvanceAccepted;
    type ResultBinding = WorkflowAdvanceAcceptedBinding;
    type IdempotencyKey = u64;
    type Operation = WorkflowAdvanceOperation;
    type Decision = WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>;
    type Denial = WorkflowAdvanceDenial;
    type DenialBinding = WorkflowAdvanceDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = WorkflowAdvanceScope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;

    const IDENTITY: &'static str = "worth.query.certification.workflow-advance-binding.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.certification.workflow-advance-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.certification.workflow-advance.v1";

    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            super::super::super::schema::RetentionModel,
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

impl ApplicationCapabilityMutationBinding<DocumentRetentionSchema> for WorkflowAdvanceBinding {
    type Capability = WorkflowAdvanceCapability;
}

impl ApplicationMutationBinding<DocumentRetentionSchema> for WorkflowApprovalBinding {
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        DocumentRetentionSchema,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::Control;

    type Input = WorkflowAdvanceInput;
    type InputBinding = WorkflowAdvanceInputBinding;
    type Result = WorkflowAdvanceAccepted;
    type ResultBinding = WorkflowAdvanceAcceptedBinding;
    type IdempotencyKey = u64;
    type Operation = WorkflowAdvanceOperation;
    type Decision = WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>;
    type Denial = WorkflowAdvanceDenial;
    type DenialBinding = WorkflowAdvanceDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = WorkflowAdvanceScope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;

    const IDENTITY: &'static str = "worth.query.certification.workflow-approval-binding.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.certification.workflow-approval-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.certification.workflow-approval.v1";

    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            super::super::super::schema::RetentionModel,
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

impl ApplicationCapabilityMutationBinding<DocumentRetentionSchema> for WorkflowApprovalBinding {
    type Capability = WorkflowApprovalCapability;
}

impl ApplicationMutationIntent<DocumentRetentionSchema> for WorkflowAdvanceIntent {
    type Binding = WorkflowAdvanceBinding;

    fn input(&self) -> &WorkflowAdvanceInput {
        &self.input
    }

    fn scope_binding(&self) -> WorkflowAdvanceScope {
        WorkflowAdvanceScope::new(
            select_field::<_, _, _, String, _, _>(
                super::super::super::schema::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.input.document_identity.clone(),
        )
    }
}

impl ApplicationMutationIntent<DocumentRetentionSchema> for WorkflowApprovalIntent {
    type Binding = WorkflowApprovalBinding;

    fn input(&self) -> &WorkflowAdvanceInput {
        &self.input
    }

    fn scope_binding(&self) -> WorkflowAdvanceScope {
        WorkflowAdvanceScope::new(
            select_field::<_, _, _, String, _, _>(
                super::super::super::schema::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.input.document_identity.clone(),
        )
    }
}

pub fn install_binding(
    schema: ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema>,
) -> ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema> {
    schema
        .application_mutation_binding::<WorkflowAdvanceBinding>()
        .application_mutation_binding::<WorkflowApprovalBinding>()
}

impl
    worth_query_decl::facade::application_operation::ApplicationMutationAdmissionBinding<
        DocumentRetentionSchema,
    > for WorkflowAdvanceBinding
{
    type Admission =
        worth_query_decl::facade::application_operation::ApplicationCapabilityAdmission<
            WorkflowAdvanceCapability,
        >;
}

impl
    worth_query_decl::facade::application_operation::ApplicationMutationAdmissionBinding<
        DocumentRetentionSchema,
    > for WorkflowApprovalBinding
{
    type Admission =
        worth_query_decl::facade::application_operation::ApplicationCapabilityAdmission<
            WorkflowApprovalCapability,
        >;
}
