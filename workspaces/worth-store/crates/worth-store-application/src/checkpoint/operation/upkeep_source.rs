//! Weak Home parts let persistent upkeep rebuild its operation for each cycle.
//!
//! Between cycles the upkeep thread owns no Home, serving runtime or checkpoint
//! owner, so Home release is never held by it; a cycle after release ends it.
//! The backlog drainer keeps only the weak serving runtime, under the same rule.
use super::*;
use std::sync::Weak;

pub(crate) struct UpkeepSource {
    serving: Weak<ServingPhysicalRuntime>,
    owner: Weak<HomeCheckpointOwner>,
    world: WorldCheckpointPort,
    signal: worth_signal::facade::durability::SignalAuthoredCheckpointPort,
    native: RelationalSectionCompleteCheckpointPreparation,
    limits: ApplicationHomeCheckpointLimits,
}

impl ApplicationHomeCheckpointOperation {
    pub(in crate::checkpoint) fn upkeep_source(&self) -> UpkeepSource {
        UpkeepSource {
            serving: Arc::downgrade(&self.serving),
            owner: Arc::downgrade(&self.owner),
            world: self.world.clone(),
            signal: self.signal.clone(),
            native: self.native.clone(),
            limits: self.limits,
        }
    }
}

/// The drainer's one Home part: the serving runtime whose backlog it publishes.
pub(crate) struct BacklogSource(Weak<ServingPhysicalRuntime>);

impl UpkeepSource {
    pub(in crate::checkpoint) fn backlog(&self) -> BacklogSource {
        BacklogSource(self.serving.clone())
    }

    pub(in crate::checkpoint) fn operation(&self) -> Option<ApplicationHomeCheckpointOperation> {
        Some(ApplicationHomeCheckpointOperation::new(
            self.serving.upgrade()?,
            self.owner.upgrade()?,
            self.world.clone(),
            self.signal.clone(),
            self.native.clone(),
            self.limits,
        ))
    }
}

impl BacklogSource {
    /// One drain turn: publishes the backlog when it has reached the soft
    /// bound, and reports whether it is due again. `None` once the Home
    /// released its serving runtime.
    pub(in crate::checkpoint) fn drain(
        &self,
    ) -> Option<Result<bool, worth_store::physical_runtime::PhysicalCommittedBacklogFailure>> {
        let serving = self.0.upgrade()?;
        if serving.committed_backlog_drain_due()
            && let Err(failure) = serving.publish_committed_backlog()
        {
            return Some(Err(failure));
        }
        Some(Ok(serving.committed_backlog_drain_due()))
    }
}
