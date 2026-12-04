//! Ordinary progression requires the installed advance capability, not a business-action admission.
use super::{
    denial, ApplicationCapabilityMarkerIdentity, ApplicationOperationMarkerIdentity,
    ApplicationSchema, ApplicationWorkflowSpec, WorthQueryCompleteApplicationReadSet,
    WorthQueryInstalledApplicationWorkflowSpec, WorthQueryProjectedApplicationMutation,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

pub fn authorize_advance<Capability, Spec, Schema, Operation, Input, Scope>(
    reads: &WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >,
    installed: &WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
) -> Result<(), WorthQueryApplicationAttemptDenial>
where
    Schema: ApplicationSchema,
    Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
    Capability: ApplicationCapabilityMarkerIdentity<Schema = Schema> + 'static,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    if !installed.advance_binding_matches::<Capability, Operation>()
        || reads.admission.installed_capability_identity()
            != Some(*installed.advance_capability_identity_bytes())
    {
        return Err(denial(
            WorthQueryApplicationAttemptDenialKind::WorkflowTransitionAuthorityMismatch,
            reads.admission.operation(),
        ));
    }
    Ok(())
}
