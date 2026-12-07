use worth_query_execution_attempt::facade::ports::RecoveryHandleBindingInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_attempt::facade::ports::RecoveryHandleInternalPort as _;
use worth_query_execution_lineage::facade::ports::CommitReceiptInternalPort as _;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::provider_execution::external_dispatch::*;
mod cleanup_dispatch;
mod committed;
pub mod durable_attempt;
mod environment;
use super::super::WorthQueryApplicationCommitOutcome;
use crate::domain_computation::application_aftermath::{
    require_fresh_effect_authority, WorthQueryExternalEffectDispatch,
    WorthQueryExternalEffectTransport, WorthQueryPerformedExternalRedispatch,
    WorthQueryRecoveryEffectAuthority, WorthQueryRecoveryHandle,
};
use crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use std::sync::Arc;
use worth_query_execution_contracts::facade::WorthQueryAdmissionLapse;
use worth_query_execution_contracts::facade::WorthQueryTerminalEffectRefusal;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::{ApplicationSchema, InstalledAftermathRecoveryContract};

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    /// Installs the host's external-effect transport, once, for this runtime.
    pub fn install_external_effect_transport(
        &self,
        transport: Arc<dyn WorthQueryExternalEffectTransport>,
    ) -> Result<(), WorthQueryExternalTransportInstallationDenial> {
        self.aftermath
            .external_effect_transport
            .set(transport)
            .map_err(|_| WorthQueryExternalTransportInstallationDenial::AlreadyInstalled)
    }

    /// True when this runtime can carry a declared effect out to its rail.
    pub fn has_external_effect_transport(&self) -> bool {
        self.aftermath.external_effect_transport.get().is_some()
    }

    /// Re-dispatch the handle binding's co-committed outbox through the transport.
    ///
    /// Fresh effect authority is required before any transport call (R8.69). The
    /// outbox is read from the live handle binding — never from a caller-held
    /// receipt copy. Classification stays inside the crate-internal
    /// `dispatch_external_effect` step (R8.67). The returned proof is privately minted.
    pub fn redispatch_admitted_external_effect<Operation, Input, Scope>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,

        handle: &WorthQueryRecoveryHandle,
        authority: &WorthQueryRecoveryEffectAuthority,
        admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<WorthQueryPerformedExternalRedispatch, WorthQueryExternalRedispatchDenial> {
        match self.product_runtime.owner_ref().owner_identity().admit_incarnation(handle.home_owner()) {
            Err(worth_proof::HomeIncarnationDenial::StaleIncarnation) => return Err(WorthQueryExternalRedispatchDenial::FreshAuthority(worth_query_execution_runtime::facade::WorthQueryRecoveryHandleDenialKind::StaleIncarnation)),
            Err(worth_proof::HomeIncarnationDenial::ForeignHome) | Ok(()) => {}
        }
        let request = execution_request_for(phase, &self.product_runtime).map_err(|cause| {
            WorthQueryExternalRedispatchDenial::CompletionExecutionRequest(cause.into())
        })?;
        let execution = &request;

        require_fresh_effect_authority(handle, authority)
            .map_err(|denial| WorthQueryExternalRedispatchDenial::FreshAuthority(denial.kind()))?;
        if matches!(
            handle.binding().installed_aftermath().recovery(),
            InstalledAftermathRecoveryContract::NotAdmitted
        ) {
            return Err(WorthQueryExternalRedispatchDenial::RecoveryNotAdmitted);
        }
        if !admission.belongs_to(
            self.authority_identity(),
            &self.installed_schema.binding_identity(),
        ) {
            return Err(WorthQueryExternalRedispatchDenial::ForeignAdmission);
        }
        admission
            .validate_installed_operation(&self.installed_operations)
            .map_err(WorthQueryExternalRedispatchDenial::from_admission_authorization)?;
        handle
            .admit_home_owner(self.product_runtime.owner_ref().owner_identity())
            .map_err(|denial| WorthQueryExternalRedispatchDenial::FreshAuthority(denial.kind()))?;
        admission.refuse_stale_home_authority(self.product_runtime.owner_ref().owner_identity())
            .map_err(|_| WorthQueryExternalRedispatchDenial::FreshAuthority(worth_query_execution_runtime::facade::WorthQueryRecoveryHandleDenialKind::StaleIncarnation))?;
        if let Some(lapse) = admission.current_authority_lapse() {
            return Err(match lapse {
                WorthQueryAdmissionLapse::Cancelled => {
                    WorthQueryExternalRedispatchDenial::AdmissionCancelled
                }
                WorthQueryAdmissionLapse::DeadlineExceeded => {
                    WorthQueryExternalRedispatchDenial::AdmissionDeadlineExceeded
                }
                WorthQueryAdmissionLapse::AuthenticationExpired => {
                    WorthQueryExternalRedispatchDenial::AdmissionAuthenticationExpired
                }
            });
        }
        let Some(record) = handle.binding().dispatch_outbox() else {
            return Err(WorthQueryExternalRedispatchDenial::BindingOutboxMissing);
        };
        // A completed effect may already have released its committed owner
        // row, so the terminal owner answers before that row is read.
        self.refuse_completed_external_effect(record)
            .map_err(|refusal| match refusal {
                WorthQueryTerminalEffectRefusal::AlreadyCompleted => {
                    WorthQueryExternalRedispatchDenial::AlreadyCompleted
                }
                WorthQueryTerminalEffectRefusal::TerminalIndexUnavailable => {
                    WorthQueryExternalRedispatchDenial::TerminalIndexUnavailable
                }
            })?;
        let committed = self
            .primary_provider
            .committed_dispatch_outbox_for_binding(
                execution,
                handle.binding(),
                &self.product_runtime.owner_ref().observation_port(),
                &self.product_runtime.owner_ref().inspection_port(),
            )
            .map_err(WorthQueryExternalRedispatchDenial::OwnerReadDenied)?;
        self.require_environment_dispatch(
            admission.graph_work_branch(),
            &committed,
            phase,
            admission.publication_request(),
        )
        .map_err(WorthQueryExternalDispatchPreparationDenial::redispatch_denial)?;
        let Some(transport) = self.aftermath.external_effect_transport.get() else {
            return Err(WorthQueryExternalRedispatchDenial::TransportNotInstalled);
        };
        let dispatch = self
            .perform_committed_external_dispatch(
                execution,
                phase,
                transport.as_ref(),
                committed,
                admission.publication_request(),
                |_| {},
            )
            .map_err(WorthQueryExternalDispatchPreparationDenial::redispatch_denial)?;
        Ok(WorthQueryPerformedExternalRedispatch::record(
            WorthQueryPerformedExternalRedispatchSeal::new(
                WorthQueryExternalRedispatchMint::witness(),
                handle.authority_identity(),
                dispatch,
            ),
        ))
    }

    pub fn dispatch_committed_external_effect(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        outcome: WorthQueryApplicationCommitOutcome,
        request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    ) -> WorthQueryApplicationCommitOutcome {
        let WorthQueryApplicationCommitOutcome::Committed(receipt) = outcome else {
            return outcome;
        };
        let Some(record) = receipt.dispatch_outbox() else {
            return WorthQueryApplicationCommitOutcome::Committed(receipt);
        };
        let environment = self
            .product_runtime
            .environment_of_relational(&receipt.commit_reference().branch_id.0);
        let transport = self.aftermath.external_effect_transport.get();
        use worth_foundational::facade::OutboundPosture;
        let outbound = environment
            .as_deref()
            .map(|owner| owner.isolation().outbound());
        let release_uncontacted = || {
            if matches!(
                outbound,
                Some(
                    OutboundPosture::Scoped | OutboundPosture::Captured | OutboundPosture::Blocked
                )
            ) {
                self.primary_provider
                    .release_contained_dispatch(record.correlation());
            }
        };
        if transport.is_none() {
            release_uncontacted();
            if environment.is_none() {
                return WorthQueryApplicationCommitOutcome::Committed(receipt);
            }
        }
        let committed =
            match self.observe_committed_dispatch_outbox_with_request(execution, &receipt) {
                Ok(Some(committed)) => committed,
                Ok(None) => {
                    release_uncontacted();
                    return WorthQueryApplicationCommitOutcome::Committed(receipt);
                }
                Err(denial) => {
                    release_uncontacted();
                    return WorthQueryApplicationCommitOutcome::Committed(
                        receipt.with_external_dispatch_preparation_denial(
                            WorthQueryExternalDispatchPreparationDenial::OwnerReadDenied(denial),
                        ),
                    );
                }
            };
        let Some(transport) = transport else {
            let contained = self.require_environment_dispatch(
                &committed.commit_reference().branch_id,
                &committed,
                phase,
                request,
            );
            return WorthQueryApplicationCommitOutcome::Committed(match contained {
                Ok(()) => receipt,
                Err(denial) => receipt.with_external_dispatch_preparation_denial(denial),
            });
        };
        match self.perform_committed_external_dispatch(
            execution,
            phase,
            transport.as_ref(),
            committed,
            request,
            |_| {},
        ) {
            Ok(dispatch) => WorthQueryApplicationCommitOutcome::Committed(
                receipt.with_external_dispatch(dispatch),
            ),
            Err(denial) => WorthQueryApplicationCommitOutcome::Committed(
                receipt.with_external_dispatch_preparation_denial(denial),
            ),
        }
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: ApplicationSchema,
    {
        /// Exercise the installed outbox guard against a real committed effect.
        #[doc(hidden)]
        pub fn require_environment_dispatch_for_test(
            &self,
            acting: &worth_relational::facade::history::BranchId,
            committed: &crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxObservation,
            phase: &WorthQueryAdvancementPhase<'_>,
            request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        ) -> Result<(), WorthQueryExternalDispatchPreparationDenial> {
            self.require_environment_dispatch(acting, committed, phase, request)
        }

        #[doc(hidden)]
        pub fn perform_committed_external_dispatch_for_test(
            &self,
            execution: &worth_execution::ExecutionRequest<'_, '_>,
            phase: &WorthQueryAdvancementPhase<'_>,
            transport: &dyn WorthQueryExternalEffectTransport,
            committed: crate::domain_computation::primary_graph::WorthQueryCommittedDispatchOutboxObservation,
            request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        ) -> Result<WorthQueryExternalEffectDispatch, WorthQueryExternalDispatchPreparationDenial>
        {
            Self::perform_committed_external_dispatch(
                self,
                execution,
                phase,
                transport,
                committed,
                request,
                |_| {},
            )
        }
    }
}
