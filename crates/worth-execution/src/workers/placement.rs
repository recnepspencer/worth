use core::num::NonZeroUsize;

use worth_foundational::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};

/// Placement for independent partitions. The existing Execution authority
/// admits the worker bound and retains canonical settlement order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionPlacement {
    Serial,
    Parallel { max_workers: NonZeroUsize },
}

impl ExecutionPlacement {
    /// Selects placement while preserving the existing determinism and accounting limits.
    pub const fn apply_to(self, policy: ExecutionRequestPolicy) -> ExecutionRequestPolicy {
        let workers = self.worker_policy(policy.determinism());
        match policy.accounting() {
            Some(budget) => ExecutionRequestPolicy::new(
                workers.posture(),
                workers.determinism(),
                ExecutionBudget::new(
                    workers.max_workers(),
                    budget.charged_memory_bytes(),
                    budget.work_ceiling(),
                ),
            ),
            None => workers,
        }
    }

    /// Builds a worker-only policy for [`crate::ExecutionAuthority::request_lease`].
    /// Parallel policy may resolve serially on a serial target or at width one.
    pub const fn worker_policy(self, determinism: DeterminismContract) -> ExecutionRequestPolicy {
        let (posture, width) = match self {
            Self::Serial => (ExecutionPosture::Serial, NonZeroUsize::MIN),
            Self::Parallel { max_workers } => (ExecutionPosture::Automatic, max_workers),
        };
        ExecutionRequestPolicy::for_workers(posture, determinism, width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecting_workers_preserves_budget_and_determinism() {
        let four_workers = NonZeroUsize::new(4).unwrap();
        let serial = ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(NonZeroUsize::MIN, Some(1024), Some(50)),
        );
        let parallel = ExecutionPlacement::Parallel {
            max_workers: four_workers,
        }
        .apply_to(serial);
        assert_eq!(parallel.posture(), ExecutionPosture::Automatic);
        assert_eq!(parallel.max_workers(), four_workers);
        assert_eq!(parallel.charged_memory_bytes(), Some(1024));
        assert_eq!(parallel.work_ceiling(), Some(50));
        assert_eq!(ExecutionPlacement::Serial.apply_to(parallel), serial);
    }
}
