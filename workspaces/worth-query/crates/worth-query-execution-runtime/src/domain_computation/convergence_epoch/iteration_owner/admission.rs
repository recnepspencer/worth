use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use worth_query_admission::facade::convergence_epoch::WorthQueryAdmittedConvergenceContract;
use worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority;

use super::super::{
    WorthQueryConvergenceEpochCounters, WorthQueryConvergenceEpochDenialKind as Kind,
};
use super::core::{WorthQueryConvergenceEpochCore, WorthQueryConvergenceEpochLifecycle};
use crate::domain_computation::provider_session::graph_provider::bounded_step::provider_anchor::WorthQueryGraphProviderAnchor;
use crate::domain_computation::{
    WorthQueryConvergenceDomainProvider, WorthQueryExecutionBoundOperationAuthority,
    WorthQueryExecutionRuntime,
};

pub(super) struct EpochAdmissionRefusal {
    pub(super) kind: Kind,
    pub(super) detail: &'static str,
    pub(super) counters: WorthQueryConvergenceEpochCounters,
    pub(super) contract: WorthQueryAdmittedConvergenceContract,
    pub(super) graph: WorthQueryInstalledGraphParticipationAuthority,
}

pub(super) struct EpochAdmission {
    pub(super) core: WorthQueryConvergenceEpochCore,
    pub(super) graph: WorthQueryInstalledGraphParticipationAuthority,
    pub(super) provider: Arc<dyn WorthQueryConvergenceDomainProvider>,
}

pub(super) fn admit(
    runtime: &WorthQueryExecutionRuntime,
    operation: &WorthQueryExecutionBoundOperationAuthority,
    contract: WorthQueryAdmittedConvergenceContract,
    graph: WorthQueryInstalledGraphParticipationAuthority,
    run_identity: &str,
    logical_run_identity: &str,
    managed_mismatch_detail: &'static str,
    matches_operation: &dyn Fn() -> bool,
) -> Result<EpochAdmission, EpochAdmissionRefusal> {
    let reject = |kind, detail, counters, contract, graph| EpochAdmissionRefusal {
        kind,
        detail,
        counters,
        contract,
        graph,
    };
    let mut lifecycle =
        WorthQueryConvergenceEpochLifecycle::begin(AdmissionLifecycleEvent::operation_checked());
    if !operation.belongs_to(runtime) {
        return Err(reject(
            Kind::ForeignQueryRuntime,
            "convergence operation belongs to another Query runtime",
            lifecycle.into_counters(),
            contract,
            graph,
        ));
    }
    if !operation.belongs_to_current_installation(runtime) {
        return Err(reject(
            Kind::StaleInstallationGeneration,
            "convergence operation belongs to a stale installation generation",
            lifecycle.into_counters(),
            contract,
            graph,
        ));
    }
    lifecycle.record(AdmissionLifecycleEvent::contract_checked());
    if !operation.admits_convergence_contract(&contract) {
        return Err(reject(
            Kind::ContractOperationMismatch,
            "admitted convergence contract does not belong to the bound operation",
            lifecycle.into_counters(),
            contract,
            graph,
        ));
    }
    lifecycle.record(AdmissionLifecycleEvent::managed_run_checked());
    if !matches_operation() {
        return Err(reject(
            Kind::ManagedRunOperationMismatch,
            managed_mismatch_detail,
            lifecycle.into_counters(),
            contract,
            graph,
        ));
    }
    lifecycle.record(AdmissionLifecycleEvent::graph_checked());
    let provider = match bind_provider(operation, &contract, graph) {
        Ok(provider) => provider,
        Err((kind, detail, graph)) => {
            return Err(reject(
                kind,
                detail,
                lifecycle.into_counters(),
                contract,
                graph,
            ))
        }
    };
    let core = WorthQueryConvergenceEpochCore::new(
        operation.binding_identity(),
        logical_run_identity,
        run_identity,
        provider.graph.authority_identity(),
        contract,
        lifecycle,
    );
    Ok(EpochAdmission {
        core,
        graph: provider.graph,
        provider: provider.provider,
    })
}

pub struct AdmissionLifecycleEvent {
    kind: AdmissionLifecycleEventKind,
}

pub enum AdmissionLifecycleEventKind {
    OperationChecked,
    ContractChecked,
    ManagedRunChecked,
    GraphChecked,
}

impl AdmissionLifecycleEvent {
    fn operation_checked() -> Self {
        Self {
            kind: AdmissionLifecycleEventKind::OperationChecked,
        }
    }

    fn contract_checked() -> Self {
        Self {
            kind: AdmissionLifecycleEventKind::ContractChecked,
        }
    }

    fn managed_run_checked() -> Self {
        Self {
            kind: AdmissionLifecycleEventKind::ManagedRunChecked,
        }
    }

    fn graph_checked() -> Self {
        Self {
            kind: AdmissionLifecycleEventKind::GraphChecked,
        }
    }

    pub fn into_kind(self) -> AdmissionLifecycleEventKind {
        self.kind
    }
}

struct BoundProvider {
    graph: WorthQueryInstalledGraphParticipationAuthority,
    provider: Arc<dyn WorthQueryConvergenceDomainProvider>,
}

fn bind_provider(
    operation: &WorthQueryExecutionBoundOperationAuthority,
    contract: &WorthQueryAdmittedConvergenceContract,
    graph: WorthQueryInstalledGraphParticipationAuthority,
) -> Result<
    BoundProvider,
    (
        Kind,
        &'static str,
        WorthQueryInstalledGraphParticipationAuthority,
    ),
> {
    if !operation.admits_convergence_graph(contract, &graph) {
        return Err((
            Kind::GraphOperationMismatch,
            "installed convergence graph does not belong to the operation evidence topology",
            graph,
        ));
    }
    let Some(anchor) = graph.retain_provider_anchor::<WorthQueryGraphProviderAnchor>() else {
        return Err((
            Kind::MissingConvergenceProvider,
            "installed graph authority does not retain the execution provider anchor",
            graph,
        ));
    };
    let Some(provider) = anchor.convergence_provider() else {
        return Err((
            Kind::MissingConvergenceProvider,
            "installed graph provider does not supply convergence semantics",
            graph,
        ));
    };
    let families_match = match catch_unwind(AssertUnwindSafe(|| {
        provider.convergence_families().matches(contract)
    })) {
        Ok(matches) => matches,
        Err(_) => {
            return Err((
                Kind::ConvergenceProviderFamilyInspectionPanicked,
                "installed graph provider panicked while exposing convergence families",
                graph,
            ))
        }
    };
    if !families_match {
        return Err((
            Kind::ConvergenceProviderFamilyMismatch,
            "installed graph provider semantic families do not match the convergence contract",
            graph,
        ));
    }
    Ok(BoundProvider { graph, provider })
}
