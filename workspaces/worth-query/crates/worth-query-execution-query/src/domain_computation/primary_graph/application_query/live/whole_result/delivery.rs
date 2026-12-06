//! Strict per-delivery re-admission, authority-watermark-bounded metered
//! commit-batch polling, and footprint currentness verification.
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::ports::{
    AuthenticatedPrincipalInternalPort as _, PrimaryGraphProviderInternalPort as _,
};
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductBranchLeaseInternalPort as _, ProductObservationLeaseInternalPort as _,
    ProductRuntimeBranchLifecycleInternalPort as _,
};
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_runtime_bridge::facade::BridgeExecutionBasisTerminalDisposition;
use worth_runtime_world::facade::ProductBranchReferenceGeneration;

use super::super::outcome::WorthQueryApplicationLiveOverflow;
use super::wake_selection::WakePolicyEvidence;
use super::{
    CallbackStageObserver, NoopStageObserver, WholeResultLiveStageForTest,
    WholeResultStageObserver, WorthQueryApplicationWholeResultLiveLease,
    WorthQueryApplicationWholeResultLiveOutcome,
};
use crate::domain_computation::primary_graph::application_query::{
    authorized_read::{execute_authorized_read, refresh_governed_authorization},
    WorthQueryApplicationProjection, WorthQueryApplicationQueryAccessContext,
    WorthQueryApplicationQueryControls,
};
use crate::domain_computation::primary_graph::live_delivery::WorthQueryLiveBoundedPoll;
use crate::domain_computation::primary_graph::WorthQueryAuthenticatedPrincipal;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

const MAX_HEAD_RECHECK_ATTEMPTS: usize = 8;

impl<Schema, Query, Parameters, QueryResult, Principal, PrincipalIdentity, Scope>
    WorthQueryApplicationWholeResultLiveLease<
        '_,
        Schema,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >
where
    Schema: ApplicationSchema,
    QueryResult: WorthQueryApplicationProjection<Schema, Query>,
{
    pub fn next(
        &mut self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        request: &WorthQueryRequestScope,
    ) -> WorthQueryApplicationWholeResultLiveOutcome<Query, QueryResult> {
        self.next_with_observer(phase, principal, request, NoopStageObserver)
    }

    #[doc(hidden)]
    pub fn next_with_stage_hook_for_test(
        &mut self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        request: &WorthQueryRequestScope,
        hook: &mut dyn FnMut(WholeResultLiveStageForTest),
    ) -> WorthQueryApplicationWholeResultLiveOutcome<Query, QueryResult> {
        self.next_with_observer(phase, principal, request, CallbackStageObserver(hook))
    }

    fn next_with_observer<O: WholeResultStageObserver>(
        &mut self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        request: &WorthQueryRequestScope,
        mut observer: O,
    ) -> WorthQueryApplicationWholeResultLiveOutcome<Query, QueryResult> {
        let Some(loan) = self.runtime.lend() else {
            return WorthQueryApplicationWholeResultLiveOutcome::Closed;
        };
        let runtime = &*loan;
        let phase_request = match execution_request_for(phase, &runtime.product_runtime) {
            Ok(request) => request,
            Err(_) => {
                return WorthQueryApplicationWholeResultLiveOutcome::AuthorizationDenied(Box::new(
                    WorthQueryOperationAuthorizationDenial::new(
                        WorthQueryOperationAuthorizationDenialKind::Refused(
                            AuthorizationRefusal::ForeignPhase,
                        ),
                        "phase-custody",
                    ),
                ))
            }
        };
        let execution = &phase_request;
        if let Some(outcome) = self.observe_interruption(request) {
            return outcome;
        }
        self.controls.replace_request(request.clone());
        let watermark = match self.admit_head_and_authority(runtime, execution, principal) {
            Ok(watermark) => watermark,
            Err(outcome) => return outcome,
        };
        observer.on_stage(WholeResultLiveStageForTest::AfterInitialAuthorityBeforePoll);
        self.poll_until_invalidated(runtime, execution, principal, request, watermark, observer)
    }

    pub(super) fn admit_head_and_authority(
        &mut self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
    ) -> Result<
        ProductBranchReferenceGeneration,
        WorthQueryApplicationWholeResultLiveOutcome<Query, QueryResult>,
    > {
        let current_branch = runtime
            .product_runtime
            .admit_product_branch(&self.opening_branch)
            .map_err(|cause| self.handle_basis_admission_denial(cause))?;
        if current_branch.observation().lifecycle_incarnation() != self.opening_incarnation {
            return Err(
                if self.terminate(BridgeExecutionBasisTerminalDisposition::Completed) {
                    WorthQueryApplicationWholeResultLiveOutcome::Closed
                } else {
                    WorthQueryApplicationWholeResultLiveOutcome::Unavailable
                },
            );
        }
        let watermark = current_branch.observation().reference_generation();
        self.admit_current_authority(runtime, execution, current_branch.read_lease(), principal)?;
        Ok(watermark)
    }

    /// Re-observes World head before returning `Pending`, `Overflow`, or
    /// `Delivered`. If World moved past `watermark`, re-runs full authority
    /// admission at the new head so concurrent revocations fail closed immediately.
    pub(super) fn confirm_authority_at_head(
        &mut self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        watermark: &mut ProductBranchReferenceGeneration,
    ) -> Result<bool, WorthQueryApplicationWholeResultLiveOutcome<Query, QueryResult>> {
        let current_branch = runtime
            .product_runtime
            .admit_product_branch(&self.opening_branch)
            .map_err(|cause| self.handle_basis_admission_denial(cause))?;
        if current_branch.observation().lifecycle_incarnation() != self.opening_incarnation {
            return Err(
                if self.terminate(BridgeExecutionBasisTerminalDisposition::Completed) {
                    WorthQueryApplicationWholeResultLiveOutcome::Closed
                } else {
                    WorthQueryApplicationWholeResultLiveOutcome::Unavailable
                },
            );
        }
        let current_generation = current_branch.observation().reference_generation();
        if current_generation == *watermark {
            return Ok(false);
        }
        self.admit_current_authority(runtime, execution, current_branch.read_lease(), principal)?;
        *watermark = current_generation;
        Ok(true)
    }

    fn admit_current_authority(
        &mut self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
        current_product: crate::basis::WorthQueryProductObservationLease,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
    ) -> Result<(), WorthQueryApplicationWholeResultLiveOutcome<Query, QueryResult>> {
        let application_basis = runtime
            .retain_product_application_basis(execution, current_product.observation())
            .map_err(|cause| self.handle_basis_admission_denial(cause))?;
        let controls = WorthQueryApplicationQueryControls::product_live(
            current_product,
            application_basis,
            self.controls.maximum_materialized_record_count(),
            self.controls.request(),
        );
        let governance = std::mem::replace(
            &mut self.governance,
            crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryApplicationQueryGovernance::Public,
        );
        let mut plan = {
            let access = WorthQueryApplicationQueryAccessContext::new(principal, &self.scope);
            match runtime.readmit_application_query_live(
                execution,
                &self.query,
                &access,
                governance,
                self.parameters.clone(),
                controls,
            ) {
                Ok(plan) => plan,
                Err(denial) => return Err(self.handle_admission_denial(denial)),
            }
        };
        if let Err(denial) = refresh_governed_authorization(execution, runtime, &mut plan) {
            let _ = plan.basis.release();
            return Err(self.handle_read_denial(denial));
        }
        let (observed, _, read_proof) =
            match execute_authorized_read(execution, runtime, &plan, |_, _, _| {
                Ok(
                    crate::domain_computation::provider_session::WorthQueryObservedGraphReadWork {
                        examined_candidates: 0,
                        projected_records: 0,
                        projected_fields: 0,
                        relation_records_examined: 0,
                        ordering_comparisons: 0,
                    },
                )
            }) {
                Ok(ok) => ok,
                Err(denial) => {
                    let _ = plan.basis.release();
                    return Err(self.handle_read_denial(denial));
                }
            };
        let governance = plan.take_governance();
        let basis_release = plan.basis.release();
        if !basis_release.released()
            || plan
                .graph_work
                .complete_query_read(read_proof, observed, basis_release)
                .is_err()
        {
            return Err(
                self.terminate_outcome(WorthQueryApplicationWholeResultLiveOutcome::Unavailable)
            );
        }
        if let Some(selection) = &self.wake_selection {
            selection
                .record_current_authority(
                    execution,
                    &runtime.authorization_clock,
                    principal.clock(),
                    principal.valid_until(),
                    WakePolicyEvidence {
                        registry: &runtime.authorization,
                        read: &plan.authorization,
                        governance: &governance,
                        principal: principal.principal_entity_id(),
                        scope: self.scope.entity_id(),
                    },
                )
                .map_err(|stop| self.handle_footprint_stop(stop))?;
        }
        self.governance = governance;
        Ok(())
    }

    fn poll_until_invalidated<O: WholeResultStageObserver>(
        &mut self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
        request: &WorthQueryRequestScope,
        mut watermark: ProductBranchReferenceGeneration,
        mut observer: O,
    ) -> WorthQueryApplicationWholeResultLiveOutcome<Query, QueryResult> {
        let mut recheck_attempts = 0_usize;
        loop {
            if let Some(outcome) = self.observe_interruption(request) {
                return outcome;
            }
            let poll_result = {
                let Some(subscription) = self.subscription.as_ref() else {
                    return WorthQueryApplicationWholeResultLiveOutcome::Closed;
                };
                runtime
                    .primary_provider
                    .live_delivery_ref()
                    .poll_funded_bounded(execution, subscription, watermark)
            };
            let poll = match poll_result {
                Ok(poll) => poll,
                Err(denial) => return self.handle_live_admission_denial(denial),
            };
            let batch_cell = match poll {
                WorthQueryLiveBoundedPoll::Batch(batch) => batch,
                WorthQueryLiveBoundedPoll::HeadAdvanced => {
                    observer.on_stage(WholeResultLiveStageForTest::HeadAdvanced);
                    recheck_attempts += 1;
                    if recheck_attempts > MAX_HEAD_RECHECK_ATTEMPTS {
                        return self.terminate_outcome(
                            WorthQueryApplicationWholeResultLiveOutcome::Unavailable,
                        );
                    }
                    watermark = match self.admit_head_and_authority(runtime, execution, principal) {
                        Ok(next) => next,
                        Err(outcome) => return outcome,
                    };
                    continue;
                }
                WorthQueryLiveBoundedPoll::Pending => {
                    observer.on_stage(WholeResultLiveStageForTest::AfterPollBeforePendingConfirm);
                    match self.confirm_authority_at_head(
                        runtime,
                        execution,
                        principal,
                        &mut watermark,
                    ) {
                        Ok(false) => {
                            return WorthQueryApplicationWholeResultLiveOutcome::Pending;
                        }
                        Ok(true) => {
                            recheck_attempts += 1;
                            if recheck_attempts > MAX_HEAD_RECHECK_ATTEMPTS {
                                return self.terminate_outcome(
                                    WorthQueryApplicationWholeResultLiveOutcome::Unavailable,
                                );
                            }
                            continue;
                        }
                        Err(outcome) => return outcome,
                    }
                }
                WorthQueryLiveBoundedPoll::Overflow { missed } => {
                    observer.on_stage(WholeResultLiveStageForTest::AfterPollBeforeOverflowConfirm);
                    if let Err(outcome) = self.confirm_authority_at_head(
                        runtime,
                        execution,
                        principal,
                        &mut watermark,
                    ) {
                        return outcome;
                    }
                    return self.terminate_outcome(
                        WorthQueryApplicationWholeResultLiveOutcome::Overflow(
                            WorthQueryApplicationLiveOverflow::new(missed),
                        ),
                    );
                }
                WorthQueryLiveBoundedPoll::Closed => {
                    return if self.terminate(BridgeExecutionBasisTerminalDisposition::Completed) {
                        WorthQueryApplicationWholeResultLiveOutcome::Closed
                    } else {
                        WorthQueryApplicationWholeResultLiveOutcome::Unavailable
                    };
                }
            };
            let batch = batch_cell.batch();
            if let Some(publication) = batch.publication() {
                let commit = if batch_cell.has_coalesced_deliveries() {
                    None
                } else {
                    publication.original_movement().and_then(|movement| {
                        movement.component_results().relational_commit_result()
                    })
                };
                let status = match self.verify_batch_footprint(
                    runtime,
                    execution,
                    batch.product(),
                    request,
                    commit,
                ) {
                    Ok(status) => status,
                    Err(outcome) => return outcome,
                };
                if !status.delivers_under(self.controls.observation()) {
                    self.acknowledge(&batch_cell);
                    continue;
                }
            }
            return self.refresh_and_deliver(
                runtime,
                execution,
                principal,
                batch.publication().cloned(),
                batch.product().retained_clone(),
                &batch_cell,
                watermark,
                observer,
            );
        }
    }
}
