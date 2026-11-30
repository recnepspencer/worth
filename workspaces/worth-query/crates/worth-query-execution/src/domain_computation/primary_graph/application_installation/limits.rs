use crate::domain_computation::execution_runtime::{
    product_world::WorthQueryProductWorldResources, WorthQueryApplicationQueryResourceProfile,
    WorthQueryOutputDemandResourceProfile,
};
use worth_runtime_bridge::facade::BridgeRuntimePolicy;
use worth_signal::facade::{runtime::SignalConditionalEvaluationBudget, SignalRuntimePolicy};

use super::WorthQueryApplicationProfile;

mod serial_presets;
pub use serial_presets::WorthQueryBoundedApplicationLimits;
#[cfg(test)]
mod tests;

/// Explicit finite resources and clock for one in-memory application.
#[derive(Clone)]
pub struct WorthQueryApplicationLimits {
    pub(super) world: WorthQueryProductWorldResources,
    pub(super) output_demands: WorthQueryOutputDemandResourceProfile,
    pub(super) queries: WorthQueryApplicationQueryResourceProfile,
    pub(super) conditionals: SignalConditionalEvaluationBudget,
    pub(super) bridge_policy: BridgeRuntimePolicy,
    signal_policy: Option<SignalRuntimePolicy>,
    pub(super) profile: WorthQueryApplicationProfile,
    pub(super) maximum_publication_records: Option<std::num::NonZeroUsize>,
    pub(super) residency_budget: Option<worth_relational::facade::config::ResidencyBudget>,
}

impl WorthQueryApplicationLimits {
    pub fn execution_funding(
        &self,
    ) -> (
        worth_foundational::ExecutionRequestPolicy,
        Option<std::sync::Arc<worth_execution::ExecutionAuthority>>,
    ) {
        self.world.execution_funding()
    }

    /// Overrides worker placement while retaining the installed funding limits.
    pub fn with_execution_placement(
        mut self,
        placement: worth_execution::workers::ExecutionPlacement,
    ) -> Self {
        let (policy, _) = self.world.execution_funding();
        self.world = self.world.with_execution_policy(placement.apply_to(policy));
        self
    }

    /// Installs the frontier pin owner a Memory Home's World serves.
    pub fn with_memory_frontier_retention(
        mut self,
        retention: std::sync::Arc<dyn worth_runtime_world::facade::RuntimeWorldRetentionPort>,
    ) -> Self {
        self.world = self.world.with_memory_frontier_retention(retention);
        self
    }

    pub fn admission_clock(&self) -> &worth_execution::MonotonicClock {
        self.world.admission_clock()
    }

    pub(super) fn bind_runtime_clock(
        mut self,
        source: Option<&crate::domain_computation::runtime_time::WorthQueryRuntimeClock>,
    ) -> Self {
        if let Some(source) = source {
            self.world = self
                .world
                .with_admission_clock(source.admission_clock().clone());
        }
        self
    }

    /// Installs the caller's process execution authority in the application's
    /// World on fresh installation or checkpoint reopen, without changing policy.
    pub fn with_execution_authority(
        mut self,
        authority: std::sync::Arc<worth_execution::ExecutionAuthority>,
    ) -> Self {
        self.world = self.world.with_execution_authority(authority);
        self
    }

    pub const fn new(
        world: WorthQueryProductWorldResources,
        queries: WorthQueryApplicationQueryResourceProfile,
        conditionals: SignalConditionalEvaluationBudget,
    ) -> Self {
        Self {
            world,
            queries,
            output_demands: WorthQueryOutputDemandResourceProfile::standard(),
            conditionals,
            bridge_policy: BridgeRuntimePolicy::operational(),
            signal_policy: None,
            profile: WorthQueryApplicationProfile::GeneralPurpose,
            maximum_publication_records: None,
            residency_budget: None,
        }
    }

    /// Installs the runtime baseline used by the application's Bridge.
    pub fn with_bridge_policy(mut self, policy: BridgeRuntimePolicy) -> Self {
        self.bridge_policy = policy;
        self
    }

    /// Installs Signal policy and its conditional evaluation budget.
    pub fn with_signal_policy(mut self, policy: SignalRuntimePolicy) -> Self {
        self.conditionals = policy.conditional_evaluation_budget;
        self.signal_policy = Some(policy);
        self
    }

    pub(super) fn signal_policy(&self) -> SignalRuntimePolicy {
        self.signal_policy
            .unwrap_or_else(SignalRuntimePolicy::development)
            .with_conditional_evaluation_budget(self.conditionals)
    }

    /// Replaces the native graph-work admission profile.
    pub const fn with_query_profile(
        mut self,
        queries: WorthQueryApplicationQueryResourceProfile,
    ) -> Self {
        self.queries = queries;
        self
    }

    /// Replaces the conditional-evaluation quotas.
    pub const fn with_signal_budget(
        mut self,
        conditionals: SignalConditionalEvaluationBudget,
    ) -> Self {
        self.conditionals = conditionals;
        self
    }

    pub const fn with_output_demand_resources(
        mut self,
        profile: WorthQueryOutputDemandResourceProfile,
    ) -> Self {
        self.output_demands = profile;
        self
    }

    /// Selects the bounded execution policy for this application's workload.
    pub const fn with_profile(mut self, profile: WorthQueryApplicationProfile) -> Self {
        self.profile = profile;
        self
    }

    /// Overrides only the finite per-commit record ceiling. Candidate admission,
    /// invariant validation, and all other selected profile policies are unchanged.
    pub const fn with_maximum_publication_records(
        mut self,
        maximum: std::num::NonZeroUsize,
    ) -> Self {
        self.maximum_publication_records = Some(maximum);
        self
    }

    /// Bounds the Home's resident working set on every open and reopen:
    /// cold regions are evicted under pressure and genuine saturation
    /// refuses with typed `MemoryExhausted`. Unset, residency is unbounded.
    pub const fn with_residency_budget(
        mut self,
        budget: worth_relational::facade::config::ResidencyBudget,
    ) -> Self {
        self.residency_budget = Some(budget);
        self
    }
}
