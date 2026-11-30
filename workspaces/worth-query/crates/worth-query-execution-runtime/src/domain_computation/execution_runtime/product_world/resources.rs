use std::sync::Arc;

use worth_execution::ExecutionAuthority;
use worth_foundational::ExecutionRequestPolicy;
use worth_runtime_world::facade::{RuntimeWorldBudgets, RuntimeWorldRetentionPort};

/// Exhaustive live resources for one Query-owned Product World.
///
/// This value is supplied by the caller and consumed at World construction.
/// Owner services continue to come from the authoritative Relational and
/// sealed Bridge installations.
#[derive(Clone)]
pub struct WorthQueryProductWorldResources {
    budgets: RuntimeWorldBudgets,
    clock: worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
    invalidation: super::super::WorthQueryInvalidationResources,
    execution: WorthQueryProductExecution,
    /// The volatile pin owner a Memory Home installs before its World is shared.
    memory_frontier_retention: Option<Arc<dyn RuntimeWorldRetentionPort>>,
}

/// How the World's requests run, handed to its builder unchanged: within
/// the required policy on the calling thread, or leased from the host's
/// authority when installed beside it. The policy is required at construction.
#[derive(Clone)]
pub struct WorthQueryProductExecution {
    pub authority: Option<Arc<ExecutionAuthority>>,
    pub policy: ExecutionRequestPolicy,
}

impl WorthQueryProductWorldResources {
    /// The declared host policy used by the complete installation advancement.
    pub fn execution_policy(&self) -> ExecutionRequestPolicy {
        self.execution.policy
    }

    pub fn install(
        budgets: worth_runtime_world::facade::RuntimeWorldBudgetInstallation,
        clock: worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
        invalidation: super::super::WorthQueryInvalidationResources,
        policy: ExecutionRequestPolicy,
    ) -> Result<Self, worth_runtime_world::facade::RuntimeWorldBudgetDenial> {
        RuntimeWorldBudgets::install(budgets)
            .map(|budgets| Self::new(budgets, clock, invalidation, policy))
    }

    pub fn new(
        budgets: RuntimeWorldBudgets,
        clock: worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
        invalidation: super::super::WorthQueryInvalidationResources,
        policy: ExecutionRequestPolicy,
    ) -> Self {
        Self {
            budgets,
            clock,
            invalidation,
            execution: WorthQueryProductExecution {
                authority: None,
                policy,
            },
            memory_frontier_retention: None,
        }
    }

    /// Installs the frontier pin owner of a Memory World before it is shared,
    /// so Memory and Directory Homes expose the same pin custody.
    pub fn with_memory_frontier_retention(
        mut self,
        retention: Arc<dyn RuntimeWorldRetentionPort>,
    ) -> Self {
        self.memory_frontier_retention = Some(retention);
        self
    }

    pub(crate) fn memory_frontier_retention(&self) -> Option<Arc<dyn RuntimeWorldRetentionPort>> {
        self.memory_frontier_retention.clone()
    }

    pub fn execution_funding(&self) -> (ExecutionRequestPolicy, Option<Arc<ExecutionAuthority>>) {
        (self.execution.policy, self.execution.authority.clone())
    }

    pub fn admission_clock(&self) -> &worth_execution::MonotonicClock {
        &self.clock
    }

    pub fn with_admission_clock(mut self, clock: worth_execution::MonotonicClock) -> Self {
        self.clock = clock;
        self
    }

    /// Supplies the host's process authority. Cloned resources share it, and
    /// every request leases the installed policy's budget.
    pub fn with_execution_authority(mut self, authority: Arc<ExecutionAuthority>) -> Self {
        self.execution.authority = Some(authority);
        self
    }

    /// Installs the policy every request runs under.
    pub fn with_execution_policy(mut self, policy: ExecutionRequestPolicy) -> Self {
        self.execution.policy = policy;
        self
    }

    pub fn invalidation_resources(&self) -> super::super::WorthQueryInvalidationResources {
        self.invalidation.clone()
    }

    pub(crate) const fn budgets(&self) -> &RuntimeWorldBudgets {
        &self.budgets
    }
}

/// Transfer the configured resources to the World installation owner.
pub fn into_world_installation_resources(
    resources: WorthQueryProductWorldResources,
) -> (
    RuntimeWorldBudgets,
    worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
    super::super::WorthQueryInvalidationResources,
    WorthQueryProductExecution,
) {
    (
        resources.budgets,
        resources.clock,
        resources.invalidation,
        resources.execution,
    )
}

pub fn product_world_resources_for_test(
    clock: worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
) -> WorthQueryProductWorldResources {
    test_product_world_resources_with_history_limit_for_test(1_024, clock)
}

pub fn test_product_world_resources_with_history_limit_for_test(
    retained_composite_commits: u64,
    clock: worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock,
) -> WorthQueryProductWorldResources {
    use worth_runtime_world::facade::RuntimeWorldBranchBudgetInstallation;
    use worth_runtime_world::facade::RuntimeWorldBudgetInstallation;
    use worth_runtime_world::facade::RuntimeWorldCustodyBudgetInstallation;
    use worth_runtime_world::facade::RuntimeWorldHistoryBudgetInstallation;
    use worth_runtime_world::facade::RuntimeWorldObservationBudgetInstallation;
    use worth_runtime_world::facade::RuntimeWorldPublicationBudgetInstallation;
    use worth_runtime_world::facade::RuntimeWorldRecoveryBudgetInstallation;
    use worth_runtime_world::facade::RuntimeWorldRetentionBudgetInstallation;

    WorthQueryProductWorldResources::new(
        RuntimeWorldBudgets::install(RuntimeWorldBudgetInstallation {
            branches: RuntimeWorldBranchBudgetInstallation {
                live_product_branches: 128,
            },
            history: RuntimeWorldHistoryBudgetInstallation {
                retained_composite_commits,
                history_metadata_bytes: 16 * 1024 * 1024,
            },
            observations: RuntimeWorldObservationBudgetInstallation {
                active_observations: 512,
            },
            publication: RuntimeWorldPublicationBudgetInstallation {
                active_publication_attempts: 128,
            },
            recovery: RuntimeWorldRecoveryBudgetInstallation {
                retained_product_unpublished_records: 128,
                retained_partial_metadata_bytes: 16 * 1024 * 1024,
            },
            retention: RuntimeWorldRetentionBudgetInstallation {
                unique_exact_component_pins: 1_024,
                in_flight_pin_acquisition_reservations: 256,
            },
            custody: RuntimeWorldCustodyBudgetInstallation {
                owner_created_component_custody_records: 256,
            },
        })
        .expect("the test Product World budget is valid"),
        clock,
        super::super::WorthQueryInvalidationResources::new(),
        ExecutionRequestPolicy::new(
            worth_foundational::ExecutionPosture::Serial,
            worth_foundational::DeterminismContract::CanonicalBitwise,
            worth_foundational::ExecutionBudget::new(
                std::num::NonZeroUsize::MIN,
                None,
                Some(8_000_000),
            ),
        ),
    )
}

mod court_doors_for_test;
