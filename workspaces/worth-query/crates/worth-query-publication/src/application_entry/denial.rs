use worth_query_declaration::facade::application_operation::ApplicationMutationIdentityDenial;
use worth_query_declaration::facade::application_query::ApplicationQueryInputPreparationDenial;
use worth_query_execution::facade::primary_graph::{
    MutationHandlerExecutionDenial, WorthQueryApplicationIdempotencyResolutionDenial,
    WorthQueryApplicationIdempotencyResolutionDenialKind, WorthQueryOperationAuthorizationDenial,
    WorthQueryOperationAuthorizationDenialKind,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationOneShotDenial, WorthQueryApplicationQueryAdmissionDenial,
    WorthQueryEntityResolutionDenial, WorthQueryPrincipalResolutionDenial,
    WorthQueryProductBranchAdmissionDenial,
};
use worth_query_installation::facade::{
    WorthQueryApplicationCapabilityInstallationDenial,
    WorthQueryApplicationOperationInstallationDenial, WorthQueryApplicationQueryInstallationDenial,
    WorthQueryApplicationQueryLimitDenial,
};

/// The kind of a `WorthQueryApplicationRequestQueryDenial`, without its detail.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationRequestQueryDenialKind {
    ExecutionRequest(
        worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    InputPreparation,
    BindingInstallation,
    Limit,
    ProductSelection,
    OutputSettlement,
    PrincipalResolution,
    ScopeResolution,
    Admission,
    Execution,
    ManagedIndex,
    ContinuationExecution,
    RequestMode,
    CapabilityInstallation,
    CapabilityAdmission,
}

/// Why an application query request was refused before or during execution.
#[derive(Debug)]
pub enum WorthQueryApplicationRequestQueryDenial {
    ExecutionRequest(
        worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    InputPreparation(ApplicationQueryInputPreparationDenial),
    BindingInstallation(WorthQueryApplicationQueryInstallationDenial),
    Limit(WorthQueryApplicationQueryLimitDenial),
    ProductSelection(WorthQueryProductBranchAdmissionDenial),
    OutputSettlement(worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenial),
    PrincipalResolution(WorthQueryPrincipalResolutionDenial),
    ScopeResolution(WorthQueryEntityResolutionDenial),
    Admission(WorthQueryApplicationQueryAdmissionDenial),
    Execution(WorthQueryApplicationOneShotDenial),
    ManagedIndex(worth_query_execution::facade::primary_graph::WorthQueryManagedIndexDenial),
    ContinuationExecution(
        worth_query_execution::facade::primary_graph::WorthQueryApplicationContinuationDenial,
    ),
    RequestMode,
    CapabilityInstallation(WorthQueryApplicationCapabilityInstallationDenial),
    CapabilityAdmission(WorthQueryOperationAuthorizationDenial),
}

impl WorthQueryApplicationRequestQueryDenial {
    /// Whether the query scope's entity lookup found no record for the given key.
    pub fn is_not_found(&self) -> bool {
        use worth_query_execution::facade::primary_graph::{
            WorthQueryEntityResolutionDenialKind as Resolution,
            WorthQueryEntityResolutionRefusalKind as Refusal,
            WorthQueryManagedIndexDenialCause as Managed,
        };
        let scope = match self {
            Self::ScopeResolution(cause) => cause,
            Self::ManagedIndex(cause) => match cause.cause() {
                Managed::Scope(scope) => scope,
                _ => return false,
            },
            _ => return false,
        };
        scope.kind() == Resolution::Refused(Refusal::UnknownEntity)
    }

    /// Whether a requested result limit was invalid or the query exceeded its row limit.
    pub fn is_result_limit(&self) -> bool {
        use worth_query_execution::facade::primary_graph::{
            WorthQueryApplicationContinuationDenialKind as Continuation,
            WorthQueryApplicationOneShotDenialKind as Read,
            WorthQueryManagedIndexDenialCause as Managed,
        };
        match self {
            Self::Limit(_) => true,
            Self::Execution(cause) => cause.kind() == Read::ResultLimitExceeded,
            Self::ContinuationExecution(cause) => cause.kind() == Continuation::ResultLimitExceeded,
            Self::ManagedIndex(cause) => matches!(
                cause.cause(),
                Managed::QueryRead(read) if read.kind() == Read::ResultLimitExceeded,
            ),
            _ => false,
        }
    }

    pub const fn kind(&self) -> WorthQueryApplicationRequestQueryDenialKind {
        match self {
            Self::ExecutionRequest(cause) => {
                WorthQueryApplicationRequestQueryDenialKind::ExecutionRequest(*cause)
            }
            Self::InputPreparation(_) => {
                WorthQueryApplicationRequestQueryDenialKind::InputPreparation
            }
            Self::BindingInstallation(_) => {
                WorthQueryApplicationRequestQueryDenialKind::BindingInstallation
            }
            Self::Limit(_) => WorthQueryApplicationRequestQueryDenialKind::Limit,
            Self::ProductSelection(_) => {
                WorthQueryApplicationRequestQueryDenialKind::ProductSelection
            }
            Self::OutputSettlement(_) => {
                WorthQueryApplicationRequestQueryDenialKind::OutputSettlement
            }
            Self::PrincipalResolution(_) => {
                WorthQueryApplicationRequestQueryDenialKind::PrincipalResolution
            }
            Self::ScopeResolution(_) => {
                WorthQueryApplicationRequestQueryDenialKind::ScopeResolution
            }
            Self::Admission(_) => WorthQueryApplicationRequestQueryDenialKind::Admission,
            Self::Execution(_) => WorthQueryApplicationRequestQueryDenialKind::Execution,
            Self::ManagedIndex(_) => WorthQueryApplicationRequestQueryDenialKind::ManagedIndex,
            Self::ContinuationExecution(_) => {
                WorthQueryApplicationRequestQueryDenialKind::ContinuationExecution
            }
            Self::RequestMode => WorthQueryApplicationRequestQueryDenialKind::RequestMode,
            Self::CapabilityInstallation(_) => {
                WorthQueryApplicationRequestQueryDenialKind::CapabilityInstallation
            }
            Self::CapabilityAdmission(_) => {
                WorthQueryApplicationRequestQueryDenialKind::CapabilityAdmission
            }
        }
    }
}

/// The kind of a `WorthQueryApplicationRequestMutationDenial`, without its detail.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationRequestMutationDenialKind {
    DurableStateAdmission(
        worth_query_execution::facade::product::WorthQueryDurableStateAdmissionDenial,
    ),
    DurableBindingAdmission(
        worth_query_installation::facade::WorthQueryApplicationOperationInstallationDenialKind,
    ),
    /// Request admission refused before any application effect.
    ExecutionRequest(
        worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    BindingInstallation,
    CapabilityInstallation,
    ProductSelection,
    PrincipalResolution,
    ScopeResolution,
    /// Authorization refused the request, or the admission's current authority
    /// lapsed before its key was resolved, for the named reason.
    Authorization(WorthQueryOperationAuthorizationDenialKind),
    /// The provider could not resolve the key yet: its snapshot or retention
    /// capacity is in use, or it could not answer. Nothing took effect.
    IdempotencyUnavailable,
    OriginalEffectReleased,
    /// Execution refused pending-publication recovery while resolving this key.
    IdempotencyExecutionDenied(
        Result<
            worth_query_execution::facade::primary_graph::WorthQueryProviderSessionDenialKind,
            worth_query_execution::facade::primary_graph::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    /// The provider has run out of snapshot or retention identities, so no
    /// key resolves until the runtime is reconfigured.
    IdempotencyIdentityExhausted,
    /// The admission that resolved the key belongs to another runtime or
    /// schema binding, or has no product to resolve against.
    IdempotencyForeignAdmission,
    /// The key's recorded intent was written by an earlier encoding that
    /// cannot be checked against this request.
    IdempotencyIntentUnverifiable,
    IdempotencyPreparationBusy,
    Identity,
    InputCapture,
    /// The handler ran and refused, or its projection, read attempt or
    /// candidate program failed.
    Handler,
    /// The binding is a workflow control step, which only a workflow transition
    /// may commit. Retrying the same request cannot succeed.
    WorkflowControl,
    /// The admission governed a different input than the request carries.
    /// Retrying the same request cannot succeed.
    InputNotAdmitted,
    /// The runtime installed no handler for the binding. Retrying the same
    /// request cannot succeed until the runtime is reconfigured.
    HandlerNotInstalled,
    SourceExpectation,
    ProgramSelection,
    ApplicationProgramRequired,
    ApplicationProgramMismatch,
    RequiresWorkflowTransition,
    WorkflowAuthoritySpent,
    WorkflowCapturedInput,
    WorkflowTransitionCurrentness,
    SignedCreation,
}

/// Why an application mutation request was refused before its commit was attempted.
#[derive(Debug)]
pub enum WorthQueryApplicationRequestMutationDenial {
    /// Request admission refused before any application effect.
    ExecutionRequest(
        worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    BindingInstallation(WorthQueryApplicationOperationInstallationDenial),
    CapabilityInstallation(WorthQueryApplicationCapabilityInstallationDenial),
    ProductSelection(WorthQueryProductBranchAdmissionDenial),
    PrincipalResolution(WorthQueryPrincipalResolutionDenial),
    ScopeResolution(WorthQueryEntityResolutionDenial),
    Authorization(WorthQueryOperationAuthorizationDenial),
    Idempotency(WorthQueryApplicationIdempotencyResolutionDenial),
    /// The idempotency key or the input could not be encoded into its canonical
    /// identity, so no retry could be told apart from a changed request. The
    /// payload names which of the two failed.
    Identity(ApplicationMutationIdentityDenial),
    InputCapture(
        worth_query_execution::publication_boundary::operation_input_capture::WorthQueryOperationInputCaptureDenial,
    ),
    Handler(MutationHandlerExecutionDenial),
    SourceExpectation(
        worth_query_execution::facade::primary_graph::WorthQuerySourceExpectationDenial,
    ),
    /// The branch's adopted program could not be inspected, so no
    /// installed owner could be chosen for it.
    ProgramSelection(
        worth_query_execution::facade::primary_graph::WorthQuerySelectedProgramInspectionDenial,
    ),
    ApplicationProgramRequired,
    ApplicationProgramMismatch,
    RequiresWorkflowTransition,
    WorkflowAuthoritySpent,
    WorkflowCapturedInput(
        worth_query_execution::publication_boundary::workflow_proposal::WorkflowCapturedInputDenial,
    ),
    WorkflowTransitionCurrentness(
        worth_query_execution::facade::primary_graph::WorthQueryApplicationAttemptDenial,
    ),
    SignedCreation(
        worth_query_execution::facade::primary_graph::WorthQuerySignedCreationPreparationDenial,
    ),
}

impl WorthQueryApplicationRequestMutationDenial {
    pub fn kind(&self) -> WorthQueryApplicationRequestMutationDenialKind {
        match self {
            Self::InputCapture(_) => WorthQueryApplicationRequestMutationDenialKind::InputCapture,
            Self::WorkflowCapturedInput(_) => {
                WorthQueryApplicationRequestMutationDenialKind::WorkflowCapturedInput
            }
            Self::SignedCreation(_) => {
                WorthQueryApplicationRequestMutationDenialKind::SignedCreation
            }
            Self::BindingInstallation(_) => {
                WorthQueryApplicationRequestMutationDenialKind::BindingInstallation
            }
            Self::CapabilityInstallation(_) => {
                WorthQueryApplicationRequestMutationDenialKind::CapabilityInstallation
            }
            Self::ProductSelection(_) => {
                WorthQueryApplicationRequestMutationDenialKind::ProductSelection
            }
            Self::PrincipalResolution(_) => {
                WorthQueryApplicationRequestMutationDenialKind::PrincipalResolution
            }
            Self::ScopeResolution(_) => {
                WorthQueryApplicationRequestMutationDenialKind::ScopeResolution
            }
            Self::Authorization(denial) => {
                WorthQueryApplicationRequestMutationDenialKind::Authorization(denial.kind())
            }
            Self::Idempotency(denial) => idempotency_kind(denial.kind()),
            Self::Identity(_) => WorthQueryApplicationRequestMutationDenialKind::Identity,
            Self::Handler(MutationHandlerExecutionDenial::ForeignAdvancementPhase(cause)) => {
                WorthQueryApplicationRequestMutationDenialKind::ExecutionRequest((*cause).into())
            }
            Self::Handler(MutationHandlerExecutionDenial::WorkflowControl) => {
                WorthQueryApplicationRequestMutationDenialKind::WorkflowControl
            }
            Self::Handler(MutationHandlerExecutionDenial::InputNotAdmitted) => {
                WorthQueryApplicationRequestMutationDenialKind::InputNotAdmitted
            }
            Self::Handler(MutationHandlerExecutionDenial::HandlerNotInstalled) => {
                WorthQueryApplicationRequestMutationDenialKind::HandlerNotInstalled
            }
            Self::Handler(MutationHandlerExecutionDenial::DurableStateAdmission(cause)) => {
                WorthQueryApplicationRequestMutationDenialKind::DurableStateAdmission(*cause)
            }
            Self::Handler(MutationHandlerExecutionDenial::DurableBindingAdmission(cause)) => {
                WorthQueryApplicationRequestMutationDenialKind::DurableBindingAdmission(
                    cause.kind(),
                )
            }
            Self::ExecutionRequest(cause) => {
                WorthQueryApplicationRequestMutationDenialKind::ExecutionRequest(*cause)
            }
            Self::Handler(
                MutationHandlerExecutionDenial::Projection(_)
                | MutationHandlerExecutionDenial::Attempt(_)
                | MutationHandlerExecutionDenial::Handler(_),
            ) => WorthQueryApplicationRequestMutationDenialKind::Handler,
            Self::SourceExpectation(_) => {
                WorthQueryApplicationRequestMutationDenialKind::SourceExpectation
            }
            Self::ProgramSelection(_) => {
                WorthQueryApplicationRequestMutationDenialKind::ProgramSelection
            }
            Self::ApplicationProgramRequired => {
                WorthQueryApplicationRequestMutationDenialKind::ApplicationProgramRequired
            }
            Self::ApplicationProgramMismatch => {
                WorthQueryApplicationRequestMutationDenialKind::ApplicationProgramMismatch
            }
            Self::RequiresWorkflowTransition => {
                WorthQueryApplicationRequestMutationDenialKind::RequiresWorkflowTransition
            }
            Self::WorkflowAuthoritySpent => {
                WorthQueryApplicationRequestMutationDenialKind::WorkflowAuthoritySpent
            }
            Self::WorkflowTransitionCurrentness(_) => {
                WorthQueryApplicationRequestMutationDenialKind::WorkflowTransitionCurrentness
            }
        }
    }
}

/// Every idempotency cause keeps the kind whose instruction can succeed.
const fn idempotency_kind(
    kind: WorthQueryApplicationIdempotencyResolutionDenialKind,
) -> WorthQueryApplicationRequestMutationDenialKind {
    use WorthQueryApplicationIdempotencyResolutionDenialKind as Resolution;
    use WorthQueryApplicationRequestMutationDenialKind as Request;
    match kind {
        Resolution::OriginalEffectReleased => Request::OriginalEffectReleased,
        Resolution::PreparationBusy => Request::IdempotencyPreparationBusy,
        Resolution::ExecutionDenied(kind) => Request::IdempotencyExecutionDenied(kind),
        Resolution::Authorization(kind) => Request::Authorization(kind),
        Resolution::ForeignAdmission => Request::IdempotencyForeignAdmission,
        Resolution::ActiveSnapshotCapacityExhausted { .. }
        | Resolution::RetentionCapacityExhausted
        | Resolution::ProviderUnavailable => Request::IdempotencyUnavailable,
        Resolution::RetentionIdentityExhausted | Resolution::SnapshotIdentityExhausted => {
            Request::IdempotencyIdentityExhausted
        }
        Resolution::RecordedIntentUnverifiable => Request::IdempotencyIntentUnverifiable,
    }
}

#[cfg(test)]
#[path = "denial/idempotency_kind_tests.rs"]
mod idempotency_kind_tests;

#[cfg(test)]
mod advancement_tests {
    use super::*;
    #[test]
    fn mutation_handler_opening_refusal_keeps_the_typed_kind() {
        use worth_query_execution::facade::application_contribution::{
            WorthQueryAdvancementDenial as Denial,
            WorthQueryManagedComputationResourceDenial as Resource,
        };
        let cause = Denial::Resource(Resource::WorkExhausted);
        let denial = WorthQueryApplicationRequestMutationDenial::ExecutionRequest(cause);
        {
            assert_eq!(
                denial.kind(),
                WorthQueryApplicationRequestMutationDenialKind::ExecutionRequest(cause)
            );
        }
    }
}
#[cfg(test)]
#[path = "denial_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

mod report;
