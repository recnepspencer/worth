//! Native instance-start command selects its separately installed capability.
pub use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;

pub struct StartBinding;
impl ApplicationMutationBinding<CapabilitySchema> for StartBinding {
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        CapabilitySchema,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::Control;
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
    const IDENTITY: &'static str = "capability-workflow.StartBinding.v1";
    const HANDLER_IDENTITY: &'static str = "capability-workflow.handler.StartBinding";
    const IDEMPOTENCY_IDENTITY: &'static str = "capability-workflow.key.StartBinding";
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
impl ApplicationCapabilityMutationBinding<CapabilitySchema> for StartBinding {
    type Capability = WorkflowInstanceStartCapability;
}
impl ApplicationMutationAdmissionBinding<CapabilitySchema> for StartBinding {
    type Admission = ApplicationCapabilityAdmission<WorkflowInstanceStartCapability>;
}
