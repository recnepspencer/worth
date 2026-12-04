//! Project canonical Query execution stops onto advancement outcomes.

use super::WorthQueryManagedComputationCheckpointDenial;
use worth_execution::{MapKernelStop, WorkCeilingDenial};

pub use worth_query_execution_contracts::facade::{
    checkpoint_denial, interruption_stop, lease_denial, memory_denial,
};

/// Native lifecycle owners keep the original admitted request's exact stop cause.
pub fn advancement_scope_stop(
    denial: WorkCeilingDenial,
) -> worth_query_execution_contracts::facade::WorthQueryAdvancementDenial {
    match denial {
        WorkCeilingDenial::Admission(denial) => {
            worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(
                lease_denial(denial),
            )
        }
        WorkCeilingDenial::Stopped(stop) => advancement_checkpoint_stop(stop),
        WorkCeilingDenial::Panicked => {
            worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Panicked
        }
    }
}

pub fn advancement_checkpoint_stop(
    stop: MapKernelStop,
) -> worth_query_execution_contracts::facade::WorthQueryAdvancementDenial {
    match checkpoint_denial(stop) {
        WorthQueryManagedComputationCheckpointDenial::Resource(resource) => {
            worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(resource)
        }
        WorthQueryManagedComputationCheckpointDenial::Interrupted(interruption) => {
            worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Interrupted(
                interruption,
            )
        }
        WorthQueryManagedComputationCheckpointDenial::NestedPatternStopped => {
            worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::NestedStopped
        }
    }
}

#[cfg(test)]
mod tests {
    use super::advancement_scope_stop;
    use crate::domain_computation::managed_run::lower_admission::bridge_read_stop;
    use worth_execution::{LeaseDenial, MemoryLimitDenial, MemoryLimitLevel, WorkCeilingDenial};
    use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
    use worth_query_execution_contracts::facade::{
        relational_execution_kind, WorthQueryManagedComputationResourceDenial,
        WorthQueryMemoryLimitLevel, WorthQueryProviderSessionDenialKind,
    };
    use worth_relational::facade::transactions::RelationalExecutionDenialCause;
    use worth_runtime_bridge::facade::BridgeExecutionDenial;

    #[test]
    fn policy_memory_ancestor_survives_all_query_denial_paths() {
        let memory = MemoryLimitDenial::Capacity {
            requested: 64,
            admitted: 16,
            level: MemoryLimitLevel::Policy { ancestor: 2 },
        };
        let expected = Ok(WorthQueryProviderSessionDenialKind::ExecutionResource {
            denial: WorthQueryManagedComputationResourceDenial::MemoryLimit {
                requested: 64,
                admitted: 16,
                level: WorthQueryMemoryLimitLevel::Policy,
            },
            partition_identity: None,
            policy_ancestor: Some(2),
        });
        let contribution = advancement_scope_stop(WorkCeilingDenial::Admission(
            LeaseDenial::MemoryExhausted(memory),
        ));
        assert_eq!(
            contribution,
            WorthQueryAdvancementDenial::Resource(
                WorthQueryManagedComputationResourceDenial::MemoryLimit {
                    requested: 64,
                    admitted: 16,
                    level: WorthQueryMemoryLimitLevel::PolicyAncestor(2),
                },
            ),
        );
        assert_eq!(contribution.provider_denial_cause(), expected);
        assert_eq!(
            bridge_read_stop(BridgeExecutionDenial::MemoryExhausted(memory)),
            expected
        );
        assert_eq!(
            relational_execution_kind(
                RelationalExecutionDenialCause::PolicyMemoryExhausted {
                    requested: 64,
                    admitted: 16,
                    ancestor: 2
                },
                None,
            ),
            expected,
        );
    }
}
