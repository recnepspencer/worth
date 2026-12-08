use std::sync::Arc;

use worth_signal::facade::SignalGraph;

use super::{
    BridgeConditionalDenial, BridgeConditionalInstallationRequest,
    BridgeInstalledConditionalLowering, BridgeOwnedConditionalInstallationRequest,
    BridgeOwnedSignalRuntime,
};
use crate::facade::RuntimeBridge;
mod authored_capture;
mod fresh_bindings;
pub use fresh_bindings::BridgeFreshAuthoredBindings;
pub(super) mod authored_readmission;
mod observed;
mod preservation;
pub use preservation::BridgeAuthoredPreservationDenial;
mod initial_source;
mod programme_handoff;
mod programme_slots;
pub use initial_source::{
    BridgeInitialSourceDenial, BridgeInitialSourcePreparationRefusal,
    BridgeInitialSourcePublication, BridgePublishedInitialSource,
};
pub use programme_handoff::{
    BridgeAuthoredProgrammeHandoffDenial, BridgePreparedAuthoredProgrammeHandoff,
};

/// The only public construction posture for a Bridge-owned conditional runtime.
/// Sealing consumes the builder, so installation authority cannot accompany the
/// operational runtime.
pub struct BridgeConditionalRuntimeBuilder {
    runtime: Box<BridgeOwnedSignalRuntime>,
    program_owner: worth_proof::InstalledBridgeProgramOwner,
    managed_clocks:
        std::collections::BTreeMap<Arc<str>, super::managed_time::BridgeManagedClockDeclaration>,
}

impl BridgeConditionalRuntimeBuilder {
    pub fn with_owned_signal_graph(
        bridge: RuntimeBridge,
        evaluation_budget: worth_signal::facade::runtime::SignalConditionalEvaluationBudget,
    ) -> Result<Self, BridgeConditionalDenial> {
        BridgeOwnedSignalRuntime::with_owned_signal_graph(bridge, evaluation_budget)
            .map(Self::from_runtime)
    }

    /// Builds the owned Signal runtime under the caller's validated policy request.
    pub fn with_signal_policy(
        bridge: RuntimeBridge,
        policy: worth_signal::facade::SignalRuntimePolicy,
    ) -> Result<Self, BridgeConditionalDenial> {
        BridgeOwnedSignalRuntime::with_policy(bridge, Box::new(SignalGraph::new()), policy)
            .map(Self::from_runtime)
    }

    pub fn new(
        bridge: RuntimeBridge,
        graph: Box<SignalGraph>,
        evaluation_budget: worth_signal::facade::runtime::SignalConditionalEvaluationBudget,
    ) -> Result<Self, BridgeConditionalDenial> {
        BridgeOwnedSignalRuntime::new(bridge, graph, evaluation_budget).map(Self::from_runtime)
    }

    pub fn install(
        &mut self,
        request: BridgeConditionalInstallationRequest,
    ) -> Result<Arc<BridgeInstalledConditionalLowering>, BridgeConditionalDenial> {
        self.runtime.install(request)
    }

    /// Install the authored nodes of a reading before the program is sealed.
    pub fn install_signal_reading(
        &mut self,
        reading: worth_signal::facade::durability::SignalReadingTopology,
    ) -> Result<worth_signal::facade::durability::InstalledSignalReading, BridgeConditionalDenial>
    {
        reading
            .install(&mut self.runtime.signal_runtime_mut().graph_mut())
            .map_err(|cause| {
                BridgeConditionalDenial::new(
                    super::BridgeConditionalDenialKind::SignalExecution(
                        super::BridgeSignalDenial::Error(cause.clone()),
                    ),
                    cause.to_string(),
                )
            })
    }

    pub fn install_owned_conditional(
        &mut self,
        request: BridgeOwnedConditionalInstallationRequest,
    ) -> Result<Arc<BridgeInstalledConditionalLowering>, BridgeConditionalDenial> {
        self.runtime.install_owned_conditional(request)
    }

    pub fn install_managed_clock(
        &mut self,
        parts: super::BridgeManagedClockInstallationParts<'_>,
    ) -> Result<super::BridgeManagedClockBinding, super::BridgeManagedTemporalDenial> {
        self.runtime
            .execution_view()
            .require_managed_clock_lowering(parts.lowering)?;
        let declaration = super::managed_time::BridgeManagedClockDeclaration::admit(
            self.runtime.bridge.signal_runtime_key,
            &self.runtime.retention,
            parts,
            None,
        )?;
        if self.managed_clocks.contains_key(declaration.identity()) {
            return Err(super::BridgeManagedTemporalDenial::new(
                super::BridgeManagedTemporalDenialKind::DuplicateClockBinding,
                "managed clock binding identity is already declared",
            ));
        }
        let binding = declaration.binding();
        self.managed_clocks
            .insert(Arc::clone(declaration.identity()), declaration);
        Ok(binding)
    }

    pub fn install_owned_async_request_response(
        &mut self,
        declaration: super::BridgeOwnedAsyncRequestResponseDeclaration,
    ) -> Result<
        crate::facade::LoweredBridgeAsyncSourceDeclaration,
        crate::facade::BridgeAsyncSourceDeclarationRejection,
    > {
        self.runtime
            .install_owned_async_request_response(declaration)
    }

    pub fn seal(mut self) -> Result<super::BridgeSealedRuntimeAssembly, BridgeConditionalDenial> {
        self.runtime.seal_conditional_operations()?;
        for (identity, declaration) in self.managed_clocks {
            let lane = declaration.seal().map_err(|denial| {
                BridgeConditionalDenial::new(
                    super::BridgeConditionalDenialKind::ManagedClockAdmission(denial.kind()),
                    denial.detail(),
                )
            })?;
            self.runtime
                .managed_clock_lanes
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(identity, Arc::new(std::sync::Mutex::new(lane)));
        }
        super::BridgeSealedRuntimeAssembly::from_sealed_runtime(*self.runtime)
    }

    pub fn baseline_semantic_dependency_count(&self) -> usize {
        self.runtime.baseline_semantic_dependency_count()
    }

    /// Installation compatibility inspection; this grants no clock authority.
    pub fn owned_async_declaration_count(&self) -> usize {
        self.runtime.owned_async_declaration_count()
    }

    pub fn active_semantic_dependency_count(&self) -> usize {
        self.runtime.active_semantic_dependency_count()
    }

    fn supports_authored_program(&self) -> bool {
        self.managed_clocks.is_empty()
            && self
                .runtime
                .async_declarations
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .values()
                .all(|row| {
                    row.source.description.retention
                        == super::BridgeOwnedAsyncRetention::ProcessLocal
                        && row.source.description.managed_queue_capacity.is_some()
                })
    }

    pub(super) fn from_runtime(runtime: BridgeOwnedSignalRuntime) -> Self {
        Self {
            runtime: Box::new(runtime),
            program_owner: worth_proof::InstalledBridgeProgramOwner::fresh(),
            managed_clocks: Default::default(),
        }
    }
}
#[cfg(test)]
#[path = "runtime_builder_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

#[cfg(test)]
fn collect_owned_inline_type_sizes(census: &mut crate::inline_type_sizes::Census) {
    {
        let mut owner = census.owner::<BridgeConditionalRuntimeBuilder>(
            "crates/worth-runtime-bridge/src/conditional_execution/runtime_builder.rs",
            "BridgeConditionalRuntimeBuilder",
            128 * 1024,
        );
        owner.field::<Box<BridgeOwnedSignalRuntime>>("runtime");
        owner.field::<std::collections::BTreeMap<
            Arc<str>,
            super::managed_time::BridgeManagedClockDeclaration,
        >>("managed_clocks");
    }
}
