//! Distinct guarded/control contracts over existing retention and revocation request contexts.
pub use super::super::grants::*;
use worth_query_host::facade::declaration::application_schema::fragment::select_field;

pub use worth_query_host::facade::{declaration::application_operation::*, primary_graph};
pub struct GuardedBinding;
impl ApplicationMutationBinding<CapabilitySchema> for GuardedBinding {
    const WORKFLOW_POSTURE:
        worth_query_host::facade::declaration::application_operation::WorkflowPosture<
            CapabilitySchema,
        > = worth_query_host::facade::declaration::application_operation::WorkflowPosture::guarded(
        || ApplicationWorkflowExecutionRequirements::occurrence_only(),
    );
    type Input = SetRetentionInput;
    type InputBinding = SetRetentionInputBinding;
    type Result = DocumentRetentionWritten;
    type ResultBinding = DocumentRetentionWrittenBinding;
    type IdempotencyKey = u64;
    type Operation = SetRetention;
    type Decision = primary_graph::WorthQueryInvariantMutationTarget<CapabilitySchema, Document>;
    type Denial = SetRetentionDenial;
    type DenialBinding = SetRetentionDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ApplicationMutationFieldScope<DocumentIdentityField>;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "capability-workflow.GuardedBinding.v1";
    const HANDLER_IDENTITY: &'static str = "capability-workflow.handler.GuardedBinding";
    const IDEMPOTENCY_IDENTITY: &'static str = "capability-workflow.key.GuardedBinding";

    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            CapabilityModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        CapabilitySchema,
        DocumentPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DocumentPrincipalBinding::reference()
    }
}
impl ApplicationCapabilityMutationBinding<CapabilitySchema> for GuardedBinding {
    type Capability = RetentionCapability;
}
impl ApplicationMutationAdmissionBinding<CapabilitySchema> for GuardedBinding {
    type Admission = ApplicationCapabilityAdmission<RetentionCapability>;
}
pub struct ControlBinding;
impl ApplicationMutationBinding<CapabilitySchema> for ControlBinding {
    const WORKFLOW_POSTURE:
        worth_query_host::facade::declaration::application_operation::WorkflowPosture<
            CapabilitySchema,
        > = worth_query_host::facade::declaration::application_operation::WorkflowPosture::Control;
    type Input = SetRetentionInput;
    type InputBinding = SetRetentionInputBinding;
    type Result = DocumentRetentionWritten;
    type ResultBinding = DocumentRetentionWrittenBinding;
    type IdempotencyKey = u64;
    type Operation = SetRetention;
    type Decision = primary_graph::WorthQueryInvariantMutationTarget<CapabilitySchema, Document>;
    type Denial = SetRetentionDenial;
    type DenialBinding = SetRetentionDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ApplicationMutationFieldScope<DocumentIdentityField>;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "capability-workflow.ControlBinding.v1";
    const HANDLER_IDENTITY: &'static str = "capability-workflow.handler.ControlBinding";
    const IDEMPOTENCY_IDENTITY: &'static str = "capability-workflow.key.ControlBinding";
    // Closed propose/effect/done graph: eight native creates and fifteen links.
    // Reuse the finite small kernel profile; domain writer limits remain separate.

    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            CapabilityModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        CapabilitySchema,
        DocumentPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DocumentPrincipalBinding::reference()
    }
}
impl ApplicationCapabilityMutationBinding<CapabilitySchema> for ControlBinding {
    type Capability = RetentionCapability;
}
impl ApplicationMutationAdmissionBinding<CapabilitySchema> for ControlBinding {
    type Admission = ApplicationCapabilityAdmission<RetentionCapability>;
}

#[path = "advance_binding.rs"]
pub mod advance;
pub use advance::AdvanceBinding;

#[path = "start_binding.rs"]
pub mod start;
pub use start::StartBinding;
