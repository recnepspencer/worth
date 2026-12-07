//! The Home's retained exact cadence answer; it schedules work only.
use super::{CheckpointSlot, HomeCheckpointOwner};
use crate::checkpoint::{cadence::CadenceMemo, ApplicationHomeCheckpointLimits as Limits};
use worth_runtime_world::facade::WorldCheckpointPort;
use worth_store::physical_runtime::ServingPhysicalRuntime;

impl HomeCheckpointOwner {
    pub(in crate::checkpoint) fn retain_cadence_memo(&self, memo: CadenceMemo) {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .cadence_memo = Some(memo);
    }

    /// Request-free and never waiting on World: true only when no attempt or
    /// discard is pending and the retained inspection proves none is due.
    pub(in crate::checkpoint) fn advancement_is_not_due(
        &self,
        serving: &ServingPhysicalRuntime,
        world: &WorldCheckpointPort,
        limits: Limits,
    ) -> bool {
        let (memo, native) = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            match (&state.slot, state.derived_discarded, state.cadence_memo) {
                (CheckpointSlot::Idle, false, Some(memo)) => (memo, state.acknowledged_native),
                _ => return false,
            }
        };
        let Ok(world) = world.acknowledged_positions() else {
            return false;
        };
        let Some(global) = self.global_coverage() else {
            return false;
        };
        let Some(reachability) = crate::checkpoint::cadence::reachability_coverage(serving) else {
            return false;
        };
        memo.proves_not_due(
            serving,
            crate::checkpoint::cadence::coverage(native, world, global, reachability),
            self.uncovered_wal_bytes(serving),
            limits,
        )
    }

    pub(in crate::checkpoint) fn global_coverage(&self) -> Option<u64> {
        match self
            .global_relational
            .get()
            .and_then(std::sync::Weak::upgrade)
        {
            Some(global) => global.covered_position(),
            None => Some(0),
        }
    }
}
