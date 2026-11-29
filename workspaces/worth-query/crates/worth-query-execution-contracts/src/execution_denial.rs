//! Translate physical execution refusals and stops into Query contracts.

use worth_execution::{
    LeaseDenial, MapKernelStop, MemoryLimitDenial, MemoryLimitLevel, WorkCeilingDenial,
};

use crate::computation_denial::{
    WorthQueryManagedComputationCheckpointDenial, WorthQueryManagedComputationInterruption,
    WorthQueryManagedComputationResourceDenial, WorthQueryMemoryLimitLevel,
};

type Resource = WorthQueryManagedComputationResourceDenial;

/// What a lease refusal is to the computation that asked for the lease.
pub const fn lease_denial(denial: LeaseDenial) -> Resource {
    match denial {
        LeaseDenial::WorkerLimitExceedsParent => Resource::WorkerLimit,
        LeaseDenial::MemoryLimitExceedsParent => Resource::PolicyMemoryLimit,
        LeaseDenial::WorkLimitExceedsParent => Resource::WorkLimit,
        LeaseDenial::MemoryExhausted(denial) => memory_denial(denial),
        LeaseDenial::ChargedBytesOverflow => Resource::ChargedBytesOverflow,
        LeaseDenial::UnrelatedNestedLease => Resource::NestedLeaseMisuse,
        LeaseDenial::NoActiveExecutionScope => Resource::NoActiveExecutionScope,
        LeaseDenial::EquivalenceContractUnavailable => Resource::EquivalenceContractUnavailable,
    }
}

/// A refused reservation, with the bytes it asked for, the limit that
/// refused and the room it left. A run's refusal and a reservation's have
/// this one spelling.
pub const fn memory_denial(denial: MemoryLimitDenial) -> Resource {
    match denial {
        MemoryLimitDenial::CounterOverflow { .. } => Resource::ChargedBytesOverflow,
        MemoryLimitDenial::Capacity {
            requested,
            admitted,
            level,
        } => Resource::MemoryLimit {
            requested,
            admitted,
            level: match level {
                MemoryLimitLevel::Policy { ancestor: 0 } => WorthQueryMemoryLimitLevel::Policy,
                MemoryLimitLevel::Policy { ancestor } => {
                    WorthQueryMemoryLimitLevel::PolicyAncestor(ancestor)
                }
                MemoryLimitLevel::Process => WorthQueryMemoryLimitLevel::Process,
                MemoryLimitLevel::Declared => WorthQueryMemoryLimitLevel::Declared,
            },
        },
    }
}

/// What an owner learns at a checkpoint from the kernel stop it met. Each
/// stop is its own cause.
pub const fn checkpoint_denial(
    stop: MapKernelStop,
) -> WorthQueryManagedComputationCheckpointDenial {
    match stop {
        MapKernelStop::Cancelled => WorthQueryManagedComputationCheckpointDenial::Interrupted(
            WorthQueryManagedComputationInterruption::Cancelled,
        ),
        MapKernelStop::DeadlineElapsed => {
            WorthQueryManagedComputationCheckpointDenial::Interrupted(
                WorthQueryManagedComputationInterruption::DeadlineExceeded,
            )
        }
        MapKernelStop::WorkCeiling => {
            WorthQueryManagedComputationCheckpointDenial::Resource(Resource::WorkExhausted)
        }
        MapKernelStop::WorkCounterOverflow => {
            WorthQueryManagedComputationCheckpointDenial::Resource(Resource::WorkCounterOverflow)
        }
        MapKernelStop::AccountingUnavailable => {
            WorthQueryManagedComputationCheckpointDenial::Resource(Resource::AccountingUnavailable)
        }
        MapKernelStop::NestedStopped => {
            WorthQueryManagedComputationCheckpointDenial::NestedPatternStopped
        }
    }
}

/// The kernel stop an interruption is, for a safe point outside any kernel.
pub const fn interruption_stop(
    interruption: WorthQueryManagedComputationInterruption,
) -> MapKernelStop {
    match interruption {
        WorthQueryManagedComputationInterruption::Cancelled => MapKernelStop::Cancelled,
        WorthQueryManagedComputationInterruption::DeadlineExceeded => {
            MapKernelStop::DeadlineElapsed
        }
    }
}

use crate::provider_session_denial_kind::{
    WorthQueryProviderSessionControlStopKind as Control,
    WorthQueryProviderSessionDenialKind as Kind,
};
use worth_runtime_bridge::facade::BridgeExecutionDenial as Bridge;

pub fn provider_resource_kind(denial: Resource, partition_identity: Option<u64>) -> Kind {
    let (denial, policy_ancestor) = match denial {
        Resource::MemoryLimit {
            requested,
            admitted,
            level: WorthQueryMemoryLimitLevel::PolicyAncestor(ancestor),
        } => (
            Resource::MemoryLimit {
                requested,
                admitted,
                level: WorthQueryMemoryLimitLevel::Policy,
            },
            Some(ancestor),
        ),
        Resource::MemoryLimit {
            level: WorthQueryMemoryLimitLevel::Policy,
            ..
        } => (denial, Some(0)),
        _ => (denial, None),
    };
    Kind::ExecutionResource {
        denial,
        partition_identity,
        policy_ancestor,
    }
}

pub fn request_execution_kind(
    denial: WorkCeilingDenial,
    partition_identity: Option<u64>,
) -> Result<Kind, Control> {
    use WorthQueryManagedComputationCheckpointDenial as Checkpoint;
    Ok(match denial {
        // Capacity carries its ancestor in the resource level. Bridge can
        // also report the ancestor of an overflowing policy ledger.
        WorkCeilingDenial::Admission(LeaseDenial::MemoryExhausted(
            MemoryLimitDenial::CounterOverflow {
                level: MemoryLimitLevel::Policy { ancestor },
                ..
            },
        )) => Kind::ExecutionResource {
            denial: Resource::ChargedBytesOverflow,
            partition_identity,
            policy_ancestor: Some(ancestor),
        },
        WorkCeilingDenial::Admission(denial) => {
            provider_resource_kind(lease_denial(denial), partition_identity)
        }
        WorkCeilingDenial::Stopped(stop) => match checkpoint_denial(stop) {
            Checkpoint::Resource(denial) => provider_resource_kind(denial, partition_identity),
            Checkpoint::Interrupted(WorthQueryManagedComputationInterruption::Cancelled) => {
                return Err(Control::Cancelled)
            }
            Checkpoint::Interrupted(WorthQueryManagedComputationInterruption::DeadlineExceeded) => {
                return Err(Control::TimedOut)
            }
            Checkpoint::NestedPatternStopped => {
                Kind::ExecutionNestedPatternStopped { partition_identity }
            }
        },
        WorkCeilingDenial::Panicked => Kind::ExecutionWorkerPanicked { partition_identity },
    })
}

pub fn bridge_execution_kind(cause: Bridge) -> Result<Kind, Control> {
    use WorkCeilingDenial::{Admission, Stopped};
    let denial = match cause {
        Bridge::WorkerLimitExceedsParent => Admission(LeaseDenial::WorkerLimitExceedsParent),
        Bridge::MemoryLimitExceedsParent => Admission(LeaseDenial::MemoryLimitExceedsParent),
        Bridge::WorkLimitExceedsParent => Admission(LeaseDenial::WorkLimitExceedsParent),
        Bridge::MemoryExhausted(denial) => Admission(LeaseDenial::MemoryExhausted(denial)),
        Bridge::ChargedBytesOverflow => Admission(LeaseDenial::ChargedBytesOverflow),
        Bridge::UnrelatedNestedLease => Admission(LeaseDenial::UnrelatedNestedLease),
        Bridge::NoActiveExecutionScope => Admission(LeaseDenial::NoActiveExecutionScope),
        Bridge::EquivalenceContractUnavailable => {
            Admission(LeaseDenial::EquivalenceContractUnavailable)
        }
        Bridge::Cancelled => Stopped(MapKernelStop::Cancelled),
        Bridge::DeadlineElapsed => Stopped(MapKernelStop::DeadlineElapsed),
        Bridge::WorkCounterOverflow => Stopped(MapKernelStop::WorkCounterOverflow),
        Bridge::AccountingUnavailable => Stopped(MapKernelStop::AccountingUnavailable),
        Bridge::WorkCeiling => Stopped(MapKernelStop::WorkCeiling),
        Bridge::NestedStopped => Stopped(MapKernelStop::NestedStopped),
        Bridge::Panicked => WorkCeilingDenial::Panicked,
    };
    request_execution_kind(denial, None)
}
