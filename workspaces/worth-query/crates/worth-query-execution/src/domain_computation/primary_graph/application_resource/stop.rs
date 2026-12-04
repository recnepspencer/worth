//! Stops preserve the actual failing owner and any already allocated row.
use super::{
    admission::ResourceAdmissionDenial, provider::AttemptIssuanceDenial,
    storage::ResourceStorageDenial, value_capture::ResourceValueDenial,
};
use crate::domain_computation::primary_graph::admitted_capture::CaptureStop;
use worth_execution::WorkCeilingDenial;
use worth_query_execution_query::facade::ports::ResourceActionDenialInternalPort as _;

pub use worth_query_execution_query::facade::domain_computation::primary_graph::application_resource::{
    ResourceCausePort, WorthQueryResourceActionDenial, WorthQueryResourceEffectRefusal,
    WorthQueryResourceRecoveryCloseStop, WorthQueryResourceStopKind,
};

#[expect(
    dead_code,
    reason = "original typed refusal is retained opaquely; disclosure uses approved projections"
)]
pub(super) enum ResourceCause {
    Unavailable,
    Obligation(super::super::query_obligations::QueryObligationDenial),
    Request(WorkCeilingDenial),
    Control(worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption),
    Advancement(
        crate::domain_computation::primary_graph::application_contribution::WorthQueryAdvancementDenial,
    ),
    Selection(crate::basis::WorthQueryProductBranchAdmissionDenial),
    Principal(crate::domain_computation::primary_graph::WorthQueryPrincipalResolutionDenial),
    Scope(crate::domain_computation::primary_graph::WorthQueryEntityResolutionDenial),
    ScopeCapture(
        Result<
            crate::domain_computation::WorthQueryProviderSessionDenialKind,
            crate::domain_computation::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    ParameterCapture(crate::domain_computation::primary_graph::WorthQueryApplicationAttemptDenial),
    Admission(ResourceAdmissionDenial),
    Storage(ResourceStorageDenial),
    Value(CaptureStop<ResourceValueDenial>),
    Clock(worth_query_installation::facade::WorthQueryNamedClockFailure),
    Native(worth_runtime_world::facade::RuntimeWorldOwnedAsyncRequestAdmissionDenial),
    Revalidation(worth_runtime_world::facade::RuntimeWorldOwnedAsyncManagedRevalidationDenial),
    Bridge(worth_runtime_bridge::facade::BridgeConditionalDenial),
    Managed(worth_runtime_bridge::facade::BridgeOwnedAsyncManagedDenial),
    Completion(worth_runtime_bridge::facade::BridgeAsyncCompletionRejection),
    DeniedCompletion(worth_runtime_bridge::facade::BridgeOwnedAsyncCompletionAdmission),
    Provider(super::WorthQueryResourceProviderFailure),
    Ingress(super::WorthQueryResourceIngressDenial),
    Scratch(worth_execution::ExecutionRequestArrayDenial),
    Attempt(AttemptIssuanceDenial),
    RecoveryHandoffRequired,
    Recovery(crate::domain_computation::application_aftermath::WorthQueryRecoveryHandleDenial),
    RecoveryAffinity(ResourceRecoveryAffinity),
    EffectTerminal(
        crate::domain_computation::primary_graph::application_runtime::WorthQueryTerminalEffectRefusal,
    ),
    EffectOutbox(
        crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxReadDenial,
    ),
}

pub(super) enum ResourceRecoveryAffinity {
    Runtime,
    Schema,
    Branch,
    Scope,
    OutboxMissing,
}

impl ResourceCausePort for ResourceCause {
    fn bridge_managed_denial(
        &self,
    ) -> Option<&worth_runtime_bridge::facade::BridgeOwnedAsyncManagedDenial> {
        match self {
            Self::Managed(cause)
            | Self::Revalidation(
                worth_runtime_world::facade::RuntimeWorldOwnedAsyncManagedRevalidationDenial::Bridge(cause),
            ) => Some(cause),
            _ => None,
        }
    }

    fn bridge_completion_rejection(
        &self,
    ) -> Option<&worth_runtime_bridge::facade::BridgeAsyncCompletionRejection> {
        match self {
            Self::Completion(cause) => Some(cause),
            _ => None,
        }
    }

    fn bridge_completion_report(
        &self,
    ) -> Option<&worth_runtime_bridge::facade::BridgeAsyncCompletionAdmissionReport> {
        match self {
            Self::DeniedCompletion(admission) => Some(admission.report()),
            _ => None,
        }
    }

    fn kind(&self) -> WorthQueryResourceStopKind {
        use ResourceCause as C;
        use WorthQueryResourceStopKind as K;
        match self {
            C::Admission(
                ResourceAdmissionDenial::Authorization(denial)
                | ResourceAdmissionDenial::DisclosureAuthorization(denial),
            ) if denial.kind()
                == crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenialKind::Refused(
                    crate::domain_computation::authorization::WorthQueryOperationAuthorizationRefusalKind::StaleIncarnation,
                ) =>
            {
                K::StaleIncarnation
            }
            C::Selection(crate::basis::WorthQueryProductBranchAdmissionDenial::Refused(
                crate::basis::WorthQueryProductBranchAdmissionRefusalKind::StaleIncarnation,
            ))
            | C::Native(
                worth_runtime_world::facade::RuntimeWorldOwnedAsyncRequestAdmissionDenial::StaleIncarnation,
            )
            | C::Revalidation(
                worth_runtime_world::facade::RuntimeWorldOwnedAsyncManagedRevalidationDenial::StaleIncarnation,
            )
            | C::ScopeCapture(Ok(
                crate::domain_computation::WorthQueryProviderSessionDenialKind::StaleIncarnation,
            )) => K::StaleIncarnation,
            C::Recovery(denial)
                if denial.kind()
                    == crate::domain_computation::application_aftermath::WorthQueryRecoveryHandleDenialKind::StaleIncarnation =>
            {
                K::StaleIncarnation
            }
            C::ParameterCapture(denial)
                if denial.request_authority().map(|cause| cause.kind())
                    == Some(
                        crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenialKind::Refused(
                            crate::domain_computation::authorization::WorthQueryOperationAuthorizationRefusalKind::StaleIncarnation,
                        ),
                    ) =>
            {
                K::StaleIncarnation
            }
            C::Unavailable => K::Unavailable,
            C::Request(_)
            | C::Control(_)
            | C::Advancement(_)
            | C::Value(CaptureStop::Request(_))
            | C::Admission(
                ResourceAdmissionDenial::Request(_) | ResourceAdmissionDenial::RequestControl(_),
            ) => K::Request,
            C::Storage(ResourceStorageDenial::CleanupPending) => K::Cleanup,
            C::Storage(ResourceStorageDenial::RecoveryHandoffRequired)
            | C::RecoveryHandoffRequired
            | C::Recovery(_)
            | C::RecoveryAffinity(_)
            | C::EffectTerminal(_)
            | C::EffectOutbox(_) => K::Recovery,
            C::Storage(_) => K::Capacity,
            C::Provider(_) | C::Ingress(_) => K::Provider,
            C::Completion(_) | C::DeniedCompletion(_) => K::Completion,
            C::Managed(_) | C::Obligation(_) => K::Cleanup,
            C::Selection(_)
            | C::Principal(_)
            | C::Scope(_)
            | C::ScopeCapture(_)
            | C::ParameterCapture(_)
            | C::Admission(_)
            | C::Value(_)
            | C::Clock(_)
            | C::Bridge(_)
            | C::Native(_)
            | C::Revalidation(_)
            | C::Scratch(_)
            | C::Attempt(_) => K::Admission,
        }
    }

    fn execution_stop(&self) -> Option<&WorkCeilingDenial> {
        match self {
            ResourceCause::Request(cause) | ResourceCause::Value(CaptureStop::Request(cause)) => {
                Some(cause)
            }
            ResourceCause::Admission(ResourceAdmissionDenial::Request(cause)) => Some(cause),
            _ => None,
        }
    }

    fn action_authorization_denial_kind(
        &self,
    ) -> Option<crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenialKind>
    {
        match self {
            ResourceCause::Admission(ResourceAdmissionDenial::Authorization(cause)) => {
                Some(cause.kind())
            }
            _ => None,
        }
    }

    fn request_interruption(
        &self,
    ) -> Option<worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption>
    {
        match self {
            ResourceCause::Control(cause)
            | ResourceCause::Admission(ResourceAdmissionDenial::RequestControl(cause)) => {
                Some(*cause)
            }
            _ => None,
        }
    }

    fn advancement_denial(
        &self,
    ) -> Option<&crate::domain_computation::primary_graph::application_contribution::WorthQueryAdvancementDenial>
{
        match self {
            ResourceCause::Advancement(cause) => Some(cause),
            _ => None,
        }
    }

    fn selection_denial(&self) -> Option<&crate::basis::WorthQueryProductBranchAdmissionDenial> {
        match self {
            ResourceCause::Selection(cause) => Some(cause),
            _ => None,
        }
    }

    fn recovery_denial(
        &self,
    ) -> Option<&crate::domain_computation::application_aftermath::WorthQueryRecoveryHandleDenial>
    {
        match self {
            ResourceCause::Recovery(cause) => Some(cause),
            _ => None,
        }
    }

    fn effect_admission_denial(&self) -> Option<WorthQueryResourceEffectRefusal> {
        use crate::domain_computation::primary_graph::application_runtime::WorthQueryTerminalEffectRefusal as Cause;
        match self {
            ResourceCause::EffectTerminal(Cause::AlreadyCompleted) => {
                Some(WorthQueryResourceEffectRefusal::AlreadyCompleted)
            }
            ResourceCause::EffectTerminal(Cause::TerminalIndexUnavailable) => {
                Some(WorthQueryResourceEffectRefusal::TerminalIndexUnavailable)
            }
            _ => None,
        }
    }
}

mod report;

impl From<ResourceCause> for WorthQueryResourceActionDenial {
    fn from(cause: ResourceCause) -> Self {
        Self::from_cause_port(Box::new(cause), None)
    }
}

/// A refused owned-effect start returns its allocated row or original recovery handle.
pub struct WorthQueryResourceOwnedEffectStartStop<Schema, Binding>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
    Binding:
        worth_query_declaration::facade::application_resource::ApplicationResourceBinding<Schema>,
{
    pub(super) resource: WorthQueryResourceStartStop<Schema, Binding>,
    pub(super) recovery:
        Option<crate::domain_computation::application_aftermath::WorthQueryRecoveryHandle>,
}

impl<Schema, Binding> WorthQueryResourceOwnedEffectStartStop<Schema, Binding>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
    Binding:
        worth_query_declaration::facade::application_resource::ApplicationResourceBinding<Schema>,
{
    pub fn into_parts(
        self,
    ) -> (
        Option<super::selector::WorthQueryApplicationResource<Schema, Binding>>,
        Option<crate::domain_computation::application_aftermath::WorthQueryRecoveryHandle>,
        WorthQueryResourceActionDenial,
    ) {
        (self.resource.handle, self.recovery, self.resource.denial)
    }
}

/// A refused Start may already own real clock, Native or provider obligations.
/// Such a row is returned through the same move-only handle for fresh cleanup.
pub struct WorthQueryResourceStartStop<Schema, Binding>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
    Binding:
        worth_query_declaration::facade::application_resource::ApplicationResourceBinding<Schema>,
{
    pub(super) handle: Option<super::selector::WorthQueryApplicationResource<Schema, Binding>>,
    pub(super) denial: WorthQueryResourceActionDenial,
}

impl<Schema, Binding> WorthQueryResourceStartStop<Schema, Binding>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
    Binding:
        worth_query_declaration::facade::application_resource::ApplicationResourceBinding<Schema>,
{
    pub fn into_parts(
        self,
    ) -> (
        Option<super::selector::WorthQueryApplicationResource<Schema, Binding>>,
        WorthQueryResourceActionDenial,
    ) {
        (self.handle, self.denial)
    }
}

#[cfg(test)]
mod incarnation_projection_tests {
    use super::*;
    use crate::domain_computation::authorization::{
        WorthQueryOperationAuthorizationDenial as Denial,
        WorthQueryOperationAuthorizationDenialKind as Kind,
        WorthQueryOperationAuthorizationRefusalKind as Refusal,
    };
    #[test]
    fn stale_disclosure_is_distinct_from_foreign_runtime_in_public_resource_stop_kind() {
        for (cause, expected) in [
            (
                Refusal::StaleIncarnation,
                WorthQueryResourceStopKind::StaleIncarnation,
            ),
            (
                Refusal::ForeignRuntime,
                WorthQueryResourceStopKind::Admission,
            ),
        ] {
            let denied = WorthQueryResourceActionDenial::from(ResourceCause::Admission(
                ResourceAdmissionDenial::DisclosureAuthorization(Denial::new(
                    Kind::Refused(cause),
                    "disclosure",
                )),
            ));
            assert_eq!(denied.kind(), expected);
        }
    }
}
