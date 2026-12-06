//! Metered lease opening for [`WorthQueryHostSession`] execution policies,
//! enforcing installed serial World ceilings whenever no physical pool is present.
use std::num::NonZeroUsize;

use worth_execution::{
    ExecutionResourceLease, LeaseDenial, LeaseRequest, MemoryLimitDenial, MemoryLimitLevel,
};
use worth_foundational::facade::{ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::{
        WorthQueryAdvancementDenial, WorthQueryManagedComputationResourceDenial,
        WorthQueryMemoryLimitLevel,
    },
    primary_graph::{WorthQueryExecutionLeaseDenial, WorthQueryPrimaryGraphApplicationRuntime},
};

use crate::application_home::DEFAULT_HOST_EXECUTION_POLICY;

/// Computes the default bounded policy for a new [`WorthQueryHostSession`].
/// A finite Home work ceiling governs its sessions. The desktop ceiling
/// supplies the bound when the Home leaves work unbounded.
pub(crate) fn default_session_policy(
    installed: Option<ExecutionRequestPolicy>,
) -> ExecutionRequestPolicy {
    let Some(installed) = installed else {
        return DEFAULT_HOST_EXECUTION_POLICY;
    };
    let default_budget = DEFAULT_HOST_EXECUTION_POLICY
        .accounting()
        .expect("default host execution policy carries a finite budget");
    let installed_budget = installed.accounting();
    let max_workers = default_budget.max_workers().min(installed.max_workers());
    let memory = match (
        default_budget.charged_memory_bytes(),
        installed_budget.and_then(|b| b.charged_memory_bytes()),
    ) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let work = installed_budget
        .and_then(|budget| budget.work_ceiling())
        .or(default_budget.work_ceiling());
    let posture = if installed.posture() == ExecutionPosture::Serial {
        ExecutionPosture::Serial
    } else {
        DEFAULT_HOST_EXECUTION_POLICY.posture()
    };
    ExecutionRequestPolicy::new(
        posture,
        installed.determinism(),
        ExecutionBudget::new(max_workers, memory, work),
    )
}

pub(crate) fn validate_installed_execution_policy(
    requested: ExecutionRequestPolicy,
    installed: ExecutionRequestPolicy,
) -> Result<(), LeaseDenial> {
    if requested.determinism() != installed.determinism() {
        return Err(LeaseDenial::EquivalenceContractUnavailable);
    }
    if requested.max_workers() > installed.max_workers() {
        return Err(LeaseDenial::WorkerLimitExceedsParent);
    }
    let installed_budget = installed.accounting();
    let requested_budget = requested.accounting();
    if let Some(parent) = installed_budget.and_then(|b| b.charged_memory_bytes())
        && requested_budget
            .and_then(|b| b.charged_memory_bytes())
            .is_none_or(|child| child > parent)
    {
        return Err(LeaseDenial::MemoryLimitExceedsParent);
    }
    if let Some(parent) = installed_budget.and_then(|b| b.work_ceiling())
        && requested_budget
            .and_then(|b| b.work_ceiling())
            .is_none_or(|child| child > parent)
    {
        return Err(LeaseDenial::WorkLimitExceedsParent);
    }
    Ok(())
}

pub(crate) fn constrain_against_installed_serial(
    requested: ExecutionRequestPolicy,
    installed: ExecutionRequestPolicy,
) -> Result<ExecutionRequestPolicy, LeaseDenial> {
    validate_installed_execution_policy(requested, installed)?;
    let installed_budget = installed.accounting();
    let requested_budget = requested.accounting();
    let effective_memory = requested_budget.and_then(|b| b.charged_memory_bytes());
    let effective_work = requested_budget.and_then(|b| b.work_ceiling());
    let effective = if effective_memory.is_some()
        || effective_work.is_some()
        || requested_budget.is_some()
        || installed_budget.is_some()
    {
        ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            installed.determinism(),
            ExecutionBudget::new(NonZeroUsize::MIN, effective_memory, effective_work),
        )
    } else {
        ExecutionRequestPolicy::for_workers(
            ExecutionPosture::Serial,
            installed.determinism(),
            NonZeroUsize::MIN,
        )
    };
    Ok(effective)
}

pub(crate) fn open_policy_lease<'a, Schema: ApplicationSchema>(
    graph: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    policy: ExecutionRequestPolicy,
    scope: &WorthQueryRequestScope,
) -> Result<ExecutionResourceLease<'a>, WorthQueryAdvancementDenial> {
    open_with_serial_fallback(graph, policy, scope, ExecutionResourceLease::serial)
}

pub(super) fn open_with_serial_fallback<'a, Schema: ApplicationSchema>(
    graph: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    policy: ExecutionRequestPolicy,
    scope: &WorthQueryRequestScope,
    serial: fn(LeaseRequest) -> Result<ExecutionResourceLease<'static>, LeaseDenial>,
) -> Result<ExecutionResourceLease<'a>, WorthQueryAdvancementDenial> {
    let installed =
        graph
            .installed_execution_policy()
            .ok_or(WorthQueryAdvancementDenial::Resource(
                WorthQueryManagedComputationResourceDenial::NoActiveExecutionScope,
            ))?;
    validate_installed_execution_policy(policy, installed).map_err(map_lease_denial)?;
    let request = LeaseRequest {
        policy,
        cancellation: scope.cancellation().execution_token(),
        deadline: scope.deadline(),
    };
    match graph.request_execution_lease(request.clone()) {
        Ok(lease) => Ok(lease),
        Err(WorthQueryExecutionLeaseDenial::Unavailable) => {
            let bounded =
                constrain_against_installed_serial(policy, installed).map_err(map_lease_denial)?;
            serial(LeaseRequest {
                policy: bounded,
                cancellation: request.cancellation,
                deadline: request.deadline,
            })
            .map_err(map_lease_denial)
        }
        Err(WorthQueryExecutionLeaseDenial::Lease(denial)) => Err(map_lease_denial(denial)),
    }
}

fn map_lease_denial(denial: LeaseDenial) -> WorthQueryAdvancementDenial {
    use WorthQueryManagedComputationResourceDenial as Resource;
    let resource = match denial {
        LeaseDenial::WorkerLimitExceedsParent => Resource::WorkerLimit,
        LeaseDenial::MemoryLimitExceedsParent => Resource::PolicyMemoryLimit,
        LeaseDenial::WorkLimitExceedsParent => Resource::WorkLimit,
        LeaseDenial::MemoryExhausted(MemoryLimitDenial::CounterOverflow { .. }) => {
            Resource::ChargedBytesOverflow
        }
        LeaseDenial::MemoryExhausted(MemoryLimitDenial::Capacity {
            requested,
            admitted,
            level,
        }) => Resource::MemoryLimit {
            requested,
            admitted,
            level: match level {
                MemoryLimitLevel::Policy { .. } => WorthQueryMemoryLimitLevel::Policy,
                MemoryLimitLevel::Process => WorthQueryMemoryLimitLevel::Process,
                MemoryLimitLevel::Declared => WorthQueryMemoryLimitLevel::Declared,
            },
        },
        LeaseDenial::ChargedBytesOverflow => Resource::ChargedBytesOverflow,
        LeaseDenial::UnrelatedNestedLease => Resource::NestedLeaseMisuse,
        LeaseDenial::NoActiveExecutionScope => Resource::NoActiveExecutionScope,
        LeaseDenial::EquivalenceContractUnavailable => Resource::EquivalenceContractUnavailable,
    };
    WorthQueryAdvancementDenial::Resource(resource)
}

impl<Schema: ApplicationSchema, Program> super::WorthQueryHostSession<'_, Schema, Program> {
    /// This session under the Home's default policy, counting no work of its
    /// caller. An inspection asks reach of records its caller may not be shown,
    /// so what that costs is the inspection's own: it neither exhausts the
    /// caller's budget nor appears in the caller's work ledger.
    pub(crate) fn inspecting(&self) -> Self {
        let installed = self.home.graph_runtime().installed_execution_policy();
        let mut session = self.clone().with_policy(default_session_policy(installed));
        session.settings.work_ledger = None;
        session
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application_home::DEFAULT_HOST_EXECUTION_WORK_CEILING;
    use worth_foundational::facade::DeterminismContract;

    #[test]
    fn session_work_policy_inherits_finite_installed_work() {
        let installed = |work| {
            ExecutionRequestPolicy::new(
                ExecutionPosture::Serial,
                DeterminismContract::CanonicalBitwise,
                ExecutionBudget::new(NonZeroUsize::MIN, Some(1024), work),
            )
        };
        let default = DEFAULT_HOST_EXECUTION_WORK_CEILING;
        assert_eq!(default_session_policy(None).work_ceiling(), Some(default));
        assert_eq!(
            default_session_policy(Some(installed(None))).work_ceiling(),
            Some(default)
        );
        for ceiling in [default / 2, default * 4] {
            let inherited = default_session_policy(Some(installed(Some(ceiling))));
            assert_eq!(inherited.work_ceiling(), Some(ceiling));
            assert_eq!(
                inherited.accounting().unwrap().charged_memory_bytes(),
                Some(1024)
            );
        }
    }
}
