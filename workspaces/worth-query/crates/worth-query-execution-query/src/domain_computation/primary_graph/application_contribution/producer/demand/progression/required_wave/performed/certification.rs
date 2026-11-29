//! Native certification issues the sole consuming key for a Current result.
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use super::super::*;
use super::PerformedMembers;
pub use worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::producer::demand::progression::required_wave::performed::certification::current_basis;
pub use current_basis::CurrentBasis;

impl PerformedMembers {
    fn current<T>(
        &self,
        value: T,
        basis: CurrentBasis,
        record: Arc<crate::domain_computation::primary_graph::application_output_demand::RequiredWorkMembership>,
    ) -> CurrentProof<T> {
        CurrentProof {
            value,
            basis,
            record,
        }
    }
}

/// A move-only key to acknowledgement, caller acceptance or requested return.
pub struct CurrentProof<T> {
    value: T,
    basis: CurrentBasis,
    record: Arc<
        crate::domain_computation::primary_graph::application_output_demand::RequiredWorkMembership,
    >,
}
impl<T> CurrentProof<T> {
    pub fn certifies_record(
        &self,
        record: &Arc<crate::domain_computation::primary_graph::application_output_demand::RequiredWorkMembership>,
    ) -> bool {
        Arc::ptr_eq(&self.record, record) && record.certified_at(&self.basis)
    }
    pub fn value(&self) -> &T {
        &self.value
    }
    pub fn into_value(self) -> T {
        self.value
    }
}

/// Certify one exact Ready cell while the wave retains one selected Product.
/// The registry's exact consumed-ID join converts PendingExact to owned
/// scheduling custody before the candidate's borrowed proof leaves scope.
pub fn certify_required_ready<'owner, Schema>(
    phase: &'owner WorthQueryAdvancementPhase<'owner>,

    runtime: &'owner WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    request_scope: &WorthQueryRequestScope,
    wave: &'owner RequiredWaveSelection<'_, Schema>,
    selected: &SelectedReadyReadmission,
    caller_installed: Option<&InstalledProducerProvider<Schema>>,
    resolved: Option<&ResolvedRequiredPredecessors<'_, Schema>>,
    producer_contacts_in_this_demand: usize,
    refresh_permission: Result<(), WorthQueryOutputDemandDenial>,
    invocation: worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,
    performed: &'owner std::cell::RefCell<performed::PerformedMembers>,
) -> Result<RequiredWaveStep<'owner, Schema>, WorthQueryOutputDemandDenial>
where
    Schema: ApplicationSchema + 'static,
{
    let candidate = runtime
        .runtime
        .primary_provider
        .graph_ref()
        .output_lineage_ref()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .resolve_required_settlement(
            runtime.runtime.authority_identity().as_u64(),
            &runtime.installed_schema.binding_identity(),
            selected.completion(),
        );
    // Without an exact candidate, Ready takes Fresh; this advance's record
    // refuses a published member unless there is evidence of change.
    let candidate = candidate.map_err(required_settlement_denial)?;

    // Only the caller's exact InterestÃƒÂ¢Ã¢â‚¬Â Ã¢â‚¬â„¢Ready join may reuse the installed
    // entry retained when that same demand was admitted. Other cues still
    // resolve their own producer through the installed table.
    performed.borrow_mut().capture(selected.key(), &candidate)?;
    let candidate = candidate.ok().flatten();
    let installed = match caller_installed {
        Some(entry) => entry,
        None => installed_for_selected_cue(runtime, selected.producer_identity())?,
    };
    let result = installed
        .executor
        .advance_ready_on_selected(
            phase,
            runtime,
            principal,
            request_scope,
            &wave.shared,
            &wave.positioned,
            selected,
            candidate.as_ref(),
            resolved,
            installed,
            wave.branch,
            producer_contacts_in_this_demand,
            refresh_permission,
            invocation,
            performed,
        )
        .map_err(|stop| match stop {
            ProducerExecutionStop::RequestAdmissionDenied(rejection) => rejection.into_denial(),
            ProducerExecutionStop::ExecutionStopped(denial) => denial,
            ProducerExecutionStop::LiveOutputNotReused { producer, reason } => {
                ProducerExecutionStop::live_output_not_reused(producer, reason)
            }
        })?;
    match result {
        RequiredCueProgress::Current(settlement) => {
            Ok(RequiredWaveStep::Current(performed.borrow().current(
                settlement,
                CurrentBasis::of(wave.shared.selected().product().observation()),
                selected.certify_current_record(CurrentBasis::of(
                    wave.shared.selected().product().observation(),
                )),
            )))
        }
        RequiredCueProgress::PendingExact(pending) => {
            let upstream = runtime
                .runtime
                .output_demands
                .pending_exact_ready_readmission(&pending, &wave.positioned)?;
            Ok(match upstream {
                PendingUpstream::Ready(ready) => RequiredWaveStep::Upstream(ready),
                PendingUpstream::Held(head) => RequiredWaveStep::Held(head),
                PendingUpstream::Unavailable(_) => RequiredWaveStep::Pending,
            })
        }
        RequiredCueProgress::PendingUnresolved => Ok(RequiredWaveStep::Pending),
        RequiredCueProgress::Fresh(plan) => Ok(RequiredWaveStep::Fresh(plan)),
    }
}

/// Frozen permits own-row truth and the native required-upstream resume.
/// Thaw follows the successor's custody: its caller's continuation, or a
/// registry frame moved to the advance that requires it. No global sweep runs.
/// A caller needing work is Pending and is retried by its driving owner.
pub fn certify_frozen_ready<'call, Schema: ApplicationSchema + 'static>(
    execution: &'call worth_execution::ExecutionRequest<'call, 'call>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    request: &WorthQueryRequestScope,
    wave: &RequiredWaveSelection<'_, Schema>,
    caller: FrozenCaller<'_, Schema>,
    invocation: &worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,
    performed: &std::cell::RefCell<PerformedMembers>,
) -> Result<FrozenCallerInspection<Schema>, WorthQueryOutputDemandDenial> {
    let FrozenCaller {
        selected,
        installed,
        contacts,
    } = caller;

    let candidate = runtime
        .runtime
        .primary_provider
        .graph_ref()
        .output_lineage_ref()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .resolve_required_settlement(
            runtime.runtime.authority_identity().as_u64(),
            &runtime.installed_schema.binding_identity(),
            selected.completion(),
        )
        .map_err(required_settlement_denial)?;

    performed.borrow_mut().capture(selected.key(), &candidate)?;
    let candidate = candidate.ok().flatten();
    let result = installed.executor.inspect_frozen_ready(crate::domain_computation::primary_graph::application_contribution::producer::execution::FrozenInspection {
            execution, runtime, principal, request, shared: &wave.shared, positioned: &wave.positioned,
            selected, candidate: candidate.as_ref(), contacts, invocation: invocation.clone(),
        })
        .map_err(|stop| match stop {
            ProducerExecutionStop::RequestAdmissionDenied(rejection) => rejection.into_denial(),
            ProducerExecutionStop::ExecutionStopped(denial) => denial,
            ProducerExecutionStop::LiveOutputNotReused { producer, reason } =>
                ProducerExecutionStop::live_output_not_reused(producer, reason),
        })?;
    Ok(match result {
        crate::domain_computation::primary_graph::application_contribution::producer::execution::FrozenCurrentInspection::Current(value) =>
            FrozenCallerInspection::Current(performed.borrow().current(value, CurrentBasis::of(wave.shared.selected().product().observation()), selected.certify_current_record(CurrentBasis::of(wave.shared.selected().product().observation())))),
        crate::domain_computation::primary_graph::application_contribution::producer::execution::FrozenCurrentInspection::PendingExact(pending) => {
            match super::super::super::super::required_continuations::RegistryDelivery::from_pending(&pending, &wave.positioned, &runtime.runtime.output_demands)? {
                super::super::super::super::required_continuations::RequiredDelivery::Delivery(delivery) => FrozenCallerInspection::RegistryDelivery(delivery),
                super::super::super::super::required_continuations::RequiredDelivery::Ready(ready) => FrozenCallerInspection::Upstream(ready),
                super::super::super::super::required_continuations::RequiredDelivery::Unavailable => FrozenCallerInspection::NotCurrent,
            }
        }
        crate::domain_computation::primary_graph::application_contribution::producer::execution::FrozenCurrentInspection::NotCurrent => {
            match super::super::super::super::required_continuations::RegistryDelivery::from_required_claim(selected, &runtime.runtime.output_demands)? {
                Some(delivery) => FrozenCallerInspection::RegistryDelivery(delivery),
                None => FrozenCallerInspection::NotCurrent,
            }
        },
    })
}
pub enum FrozenCallerInspection<Schema: ApplicationSchema> {
    Upstream(SelectedReadyReadmission),
    RegistryDelivery(super::super::super::super::required_continuations::RegistryDelivery<Schema>),
    Current(CurrentProof<Arc<WorthQueryOutputDemandSettlement>>),
    NotCurrent,
}

pub struct FrozenCaller<'a, Schema: ApplicationSchema> {
    pub selected: &'a SelectedReadyReadmission,
    pub installed: &'a InstalledProducerProvider<Schema>,
    pub contacts: usize,
}

mod court_doors_for_test {
    use super::*;

    impl PerformedMembers {
        #[doc(hidden)]
        pub fn current_for_test<T>(
            &self,
            value: T,
            basis: CurrentBasis,
            record: Arc<crate::domain_computation::primary_graph::application_output_demand::RequiredWorkMembership>,
        ) -> CurrentProof<T> {
            Self::current::<T>(self, value, basis, record)
        }
    }
}
