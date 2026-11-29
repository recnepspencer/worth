//! Distinct guarded/control contracts over existing retention and revocation request contexts.
pub use super::super::super::grants::*;
use worth_query_host::facade::declaration::application_schema::fragment::select_field;

pub use worth_query_host::facade::{declaration::application_operation::*, primary_graph};
pub struct AdvanceBinding;
impl ApplicationMutationBinding<CapabilitySchema> for AdvanceBinding {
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
    const IDENTITY: &'static str = "capability-workflow.AdvanceBinding.v1";
    const HANDLER_IDENTITY: &'static str = "capability-workflow.handler.AdvanceBinding";
    const IDEMPOTENCY_IDENTITY: &'static str = "capability-workflow.key.AdvanceBinding";
    // Native progression/acceptance uses the existing finite workflow profile.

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
impl ApplicationCapabilityMutationBinding<CapabilitySchema> for AdvanceBinding {
    type Capability = WorkflowAdvanceCapability;
}
impl ApplicationMutationAdmissionBinding<CapabilitySchema> for AdvanceBinding {
    type Admission = ApplicationCapabilityAdmission<WorkflowAdvanceCapability>;
}
