//! Weak Home parts let persistent upkeep rebuild its operation for each cycle.
//!
//! Between cycles the upkeep thread owns no Home, serving runtime or checkpoint
//! owner, so Home release is never held by it; a cycle after release ends it.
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

impl UpkeepSource {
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
