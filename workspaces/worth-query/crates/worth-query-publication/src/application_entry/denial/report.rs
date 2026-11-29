use super::*;

worth_query_admission::query_denial_report!(
    WorthQueryApplicationRequestQueryDenial, "query.request.query", "The application query request was refused.",
    match {
        Self::ExecutionRequest(cause) => (from cause),
        Self::ProductSelection(cause) => (from cause),
        Self::OutputSettlement(cause) => (from cause),
        Self::PrincipalResolution(cause) => (from cause),
        Self::ScopeResolution(cause) => (from cause),
        Self::Admission(cause) => (from cause),
        Self::Execution(cause) => (from cause),
        Self::ManagedIndex(cause) => (from cause),
        Self::ContinuationExecution(cause) => (from cause),
        Self::CapabilityAdmission(cause) => (from cause),
        Self::RequestMode => (InvalidInput),
        Self::InputPreparation(cause) => (InvalidInput; cause),
        Self::BindingInstallation(cause) => (Defect; cause),
        Self::Limit(cause) => (Exhausted; cause),
        Self::CapabilityInstallation(cause) => (Defect; cause),
    }
);

worth_query_admission::query_denial_report!(
    WorthQueryApplicationRequestMutationDenial, "query.request.mutation", "The application mutation request was refused.",
    match {
        Self::ExecutionRequest(cause) => (from cause),
        Self::ProductSelection(cause) => (from cause),
        Self::PrincipalResolution(cause) => (from cause),
        Self::ScopeResolution(cause) => (from cause),
        Self::Authorization(cause) => (from cause),
        Self::Idempotency(cause) => (from cause),
        Self::InputCapture(cause) => (from cause),
        Self::Handler(cause) => (from cause),
        Self::SourceExpectation(cause) => (from cause),
        Self::WorkflowTransitionCurrentness(cause) => (from cause),
        Self::RequiresWorkflowTransition | Self::WorkflowAuthoritySpent => (Authorization),
        Self::ApplicationProgramMismatch | Self::PreparationSpent => (Conflict),
        Self::ApplicationProgramRequired | Self::ProgramSelection(_) => (Unavailable),
        Self::SignedCreation(_) => (Defect),
        Self::WorkflowCapturedInput(_) => (InvalidInput),
        Self::BindingInstallation(cause) => (Defect; cause),
        Self::CapabilityInstallation(cause) => (Defect; cause),
        Self::Identity(_) => (InvalidInput),
    }
);
