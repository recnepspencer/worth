use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, RwLock},
};

use worth_proof::TransitionOutcome;
use worth_signal::facade::{SignalGraph, SignalRuntime};

use super::{
    BridgeConditionalDenial, BridgeConditionalDenialKind, BridgeConditionalProviderSet,
    BridgeInstalledConditionalLowering, BridgeInstalledConditionalLoweringCounters,
};
use crate::facade::RuntimeBridge;
mod home_retirement_slots;
use home_retirement_slots::{OrdinaryBridgeCustody, SignalRuntimeGuard};

pub struct BridgeConditionalInstallationRequest {
    pub contract: super::BridgeConditionalContract,
    pub location: super::BridgeConditionalLocation,
    pub registrations: Vec<crate::correspondence::BridgeSemanticCorrespondenceRegistration>,
    pub providers: BridgeConditionalProviderSet,
}

pub(super) struct AdmittedConditionalInstallationRequest {
    pub(super) request: BridgeConditionalInstallationRequest,
    pub(super) provider_admission: super::provider_admission::BridgeConditionalProviderAdmission,
    pub(super) node: Option<worth_signal::facade::NodeId>,
    pub(super) signal_branch_identity: worth_signal::facade::branch::SignalBranchIdentity,
    pub(super) dependency_extension: crate::correspondence::AdmittedSemanticDependencyExtension,
    pub(super) semantic_observation_plan:
        Option<super::semantic_observation_plan::BridgeConditionalSemanticObservationPlan>,
    pub(super) counters: BridgeInstalledConditionalLoweringCounters,
}

/// Bridge-owned ordinary conditional runtime. It retains the exact Signal
/// graph; Query never receives a raw graph or a detached node capability.
pub struct BridgeOwnedSignalRuntime {
    pub(super) bridge: OrdinaryBridgeCustody,
    pub(super) retention: Arc<super::retention::BridgeRetentionLedger>,
    pub(super) baseline_semantic_dependency_count: usize,
    pub(super) conditional_evaluation_budget:
        worth_signal::facade::runtime::SignalConditionalEvaluationBudget,
    pub(super) signal_graph_instance_id: u64,
    pub(super) signal_graph_lifecycle_probe: worth_signal::facade::SignalGraphLifecycleProbe,
    pub(super) signal_services: Option<super::service_binding::BridgeSignalServiceBinding>,
    pub(super) async_declarations:
        RwLock<BTreeMap<Arc<str>, super::owned_async::BridgeInstalledOwnedAsyncDeclaration>>,
    pub(super) async_observation_authority: Arc<()>,
    pub(super) conditional_lowerings:
        Arc<RwLock<super::lowering_registry::BridgeConditionalLoweringRegistry>>,
    pub(super) owned_conditional_targets:
        Arc<RwLock<super::owned_target_index::BridgeOwnedConditionalTargetIndex>>,
    pub(super) managed_clock_lanes: std::sync::Mutex<
        BTreeMap<Arc<str>, Arc<Mutex<super::managed_time::BridgeManagedClockLane>>>,
    >,
    pub(super) next_owned_semantic_publication: std::sync::atomic::AtomicU64,
}

impl BridgeOwnedSignalRuntime {
    pub fn owned_signal_graph_instance_id(&self) -> u64 {
        self.signal_graph_instance_id
    }

    /// Owns a fresh Signal graph behind the Bridge boundary.
    ///
    /// Callers that do not already own a topology-specific Signal graph use
    /// this constructor so raw Signal authority never crosses into them.
    pub(super) fn with_owned_signal_graph(
        bridge: RuntimeBridge,
        evaluation_budget: worth_signal::facade::runtime::SignalConditionalEvaluationBudget,
    ) -> Result<Self, BridgeConditionalDenial> {
        Self::new(bridge, Box::new(SignalGraph::new()), evaluation_budget)
    }

    pub(super) fn new(
        bridge: RuntimeBridge,
        graph: Box<SignalGraph>,
        evaluation_budget: worth_signal::facade::runtime::SignalConditionalEvaluationBudget,
    ) -> Result<Self, BridgeConditionalDenial> {
        Self::with_policy(
            bridge,
            graph,
            worth_signal::facade::SignalRuntimePolicy::development()
                .with_conditional_evaluation_budget(evaluation_budget),
        )
    }

    pub(super) fn with_policy(
        mut bridge: RuntimeBridge,
        mut graph: Box<SignalGraph>,
        policy: worth_signal::facade::SignalRuntimePolicy,
    ) -> Result<Self, BridgeConditionalDenial> {
        let evaluation_budget = policy.conditional_evaluation_budget;
        let retention =
            super::retention::BridgeRetentionLedger::new(bridge.policy.conditional_retention())
                .map_err(super::observation_retention::retention_denial)?;
        let signal_graph_instance_id = graph.installed_graph_capability().graph_instance_id();
        let signal_graph_lifecycle_probe = graph.lifecycle_probe();
        let baseline_semantic_dependency_count =
            bridge.semantic_dependency_registry.admitted_count();
        crate::correspondence::isolate_allocation_state(&mut bridge).map_err(|_| {
            BridgeConditionalDenial::new(
                BridgeConditionalDenialKind::CorrespondenceAdmission,
                "conditional runtime could not isolate its authoritative allocation state",
            )
        })?;
        graph
            .claim_aspect_lowering_owner(&bridge.signal_aspect_lowering_owner)
            .map_err(|_| {
                BridgeConditionalDenial::new(
                    BridgeConditionalDenialKind::ForeignSignalGraph,
                    "Signal graph already belongs to another lowering owner",
                )
            })?;
        let signal_runtime = SignalRuntime::builder_from_boxed_graph(graph);
        let signal_runtime = signal_runtime.runtime_policy(policy);
        let signal_runtime = signal_runtime.with_kernel_defaults();
        let signal_runtime = signal_runtime.build_validated().map_err(|error| {
            BridgeConditionalDenial::new(
                BridgeConditionalDenialKind::SignalExecution(super::BridgeSignalDenial::Error(
                    error.clone(),
                )),
                format!("Signal conditional evaluation policy was denied: {error:?}"),
            )
        })?;
        // The conditional assembly selects its own topology and policy. Other
        // Bridge clones retain the lane they were originally admitted against.
        bridge.live_subscriptions = Default::default();
        bridge.signal_runtime_key = crate::signal_runtime::fresh_signal_runtime_key();
        bridge.signal_runtime_custody =
            crate::signal_runtime::BridgeSignalRuntimeCustody::conditional(
                bridge.signal_runtime_key,
                signal_runtime,
            );
        Ok(Self {
            retention,
            bridge: OrdinaryBridgeCustody::new(bridge),
            baseline_semantic_dependency_count,
            conditional_evaluation_budget: evaluation_budget,
            signal_graph_instance_id,
            signal_graph_lifecycle_probe,
            signal_services: None,
            async_declarations: Default::default(),
            async_observation_authority: Arc::new(()),
            conditional_lowerings: Arc::new(RwLock::new(Default::default())),
            owned_conditional_targets: Arc::new(RwLock::new(Default::default())),
            managed_clock_lanes: std::sync::Mutex::new(BTreeMap::new()),
            next_owned_semantic_publication: std::sync::atomic::AtomicU64::new(0),
        })
    }

    pub(super) fn signal_runtime_mut(&mut self) -> &mut SignalRuntime<(), (), (), (), ()> {
        self.signal_runtime_slot()
            .as_deref_mut()
            .expect("serving assembly owns its original Signal runtime")
    }

    pub(super) fn signal_runtime_slot(
        &mut self,
    ) -> &mut Option<Box<crate::signal_runtime::BridgeSignalRuntime>> {
        &mut self
            .bridge
            .signal_runtime_custody
            .exclusive_state()
            .expect("Signal installation requires exclusive Bridge custody")
            .runtime
    }

    pub(super) fn lock_signal_runtime(&self) -> SignalRuntimeGuard<'_> {
        SignalRuntimeGuard::new(self.bridge.signal_runtime_custody.lock_state())
    }

    pub(super) fn install(
        &mut self,
        request: BridgeConditionalInstallationRequest,
    ) -> Result<Arc<BridgeInstalledConditionalLowering>, BridgeConditionalDenial> {
        self.install_at_node(request, None)
    }

    pub(super) fn install_at_node(
        &mut self,
        request: BridgeConditionalInstallationRequest,
        owned_node: Option<worth_signal::facade::NodeId>,
    ) -> Result<Arc<BridgeInstalledConditionalLowering>, BridgeConditionalDenial> {
        if self.signal_services.is_some() {
            return Err(BridgeConditionalDenial::new(
                BridgeConditionalDenialKind::SignalContractInstallation,
                "sealed Signal definition requires the owner installation-extension operation",
            ));
        }
        let admitted = self.admit_conditional_installation_request(request, owned_node)?;
        let mut counters = admitted.counters;
        counters.signal_node_admissions += 1;
        let TransitionOutcome::Success(node_capability) =
            self.signal_runtime_mut().graph_mut().admit_installed_node(
                admitted
                    .node
                    .expect("admitted installation retains its Signal node"),
            )
        else {
            return Err(BridgeConditionalDenial::new(
                BridgeConditionalDenialKind::SignalContractInstallation,
                "correspondence target node is stale",
            )
            .with_lowering_counters(counters));
        };
        counters.correspondence_batch_preparations += 1;
        let (signal_contract, correspondences) = {
            let bridge = &self.bridge;
            let mut runtime = self.lock_signal_runtime();
            let prepared = crate::correspondence::prepare_registered_correspondence_batch(
                bridge,
                admitted.dependency_extension.registrations(),
                runtime.graph(),
            )
            .map_err(|error| {
                BridgeConditionalDenial::new(
                    BridgeConditionalDenialKind::CorrespondenceAdmission,
                    format!(
                        "conditional correspondence batch was denied without committing partial allocation: {error:?}"
                    ),
                )
                .with_lowering_counters(counters)
            })?;
            let dependency_aspects = prepared.dependency_aspects();
            let condition_aspects = prepared
                .condition_aspects(admitted.request.contract.condition_dependency_ordinals());
            counters.signal_contract_lowerings += 1;
            let definition = super::lowering::lower_signal_contract(
                &admitted.request.contract,
                dependency_aspects,
                condition_aspects,
            )
            .map_err(|denial| denial.with_lowering_counters(counters))?;
            let signal_contract = runtime
                .graph_mut()
                .install_conditional_contract(
                    &bridge.signal_aspect_lowering_owner,
                    node_capability,
                    definition,
                )
                .map_err(|cause| {
                    BridgeConditionalDenial::new(
                        BridgeConditionalDenialKind::SignalExecution(
                            super::BridgeSignalDenial::ContractInstallation(cause),
                        ),
                        "Signal rejected the owner-bound conditional contract",
                    )
                    .with_lowering_counters(counters)
                })?;
            (signal_contract, prepared.commit())
        };
        self.commit_conditional_lowering(admitted, signal_contract, correspondences, None, counters)
    }
}

pub(super) fn lowering_key(
    lowering: &BridgeInstalledConditionalLowering,
) -> &super::lowering_registry::BridgeConditionalLoweringKey {
    &lowering.registry_key
}

impl Drop for BridgeOwnedSignalRuntime {
    fn drop(&mut self) {
        let Some(signal_runtime) = self.bridge.take_signal_runtime() else {
            return;
        };
        self.retention.close();
        self.revoke_conditional_liveness();
        self.revoke_managed_clock_liveness();
        drop(signal_runtime);
    }
}
#[cfg(test)]
#[path = "contract_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
