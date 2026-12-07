use std::sync::MutexGuard;

use super::inventory::PhysicalWalInventorySnapshot;
use super::runtime_owner::{PhysicalWalRuntimeOwner, PhysicalWalRuntimeState};

/// Short WAL-owner fence protecting one checkpoint's final publication cutover.
pub(in crate::physical_runtime::durability) struct PhysicalWalCheckpointCutover<'owner> {
    state: MutexGuard<'owner, PhysicalWalRuntimeState>,
}

impl PhysicalWalRuntimeOwner {
    pub(in crate::physical_runtime::durability) fn checkpoint_cutover(
        &self,
    ) -> Option<PhysicalWalCheckpointCutover<'_>> {
        let state = self
            .shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.sealed || state.durable_lsn_end.is_none() {
            return None;
        }
        Some(PhysicalWalCheckpointCutover { state })
    }
}

impl PhysicalWalCheckpointCutover<'_> {
    pub(in crate::physical_runtime::durability) fn inventory_snapshot(
        &self,
    ) -> PhysicalWalInventorySnapshot {
        self.state
            .segments
            .snapshot(
                self.state
                    .durable_lsn_end
                    .expect("an admitted checkpoint cutover has a durable WAL frontier"),
                super::reclamation::RecoveryScanToken::at_checkpoint(self),
            )
            .expect("an admitted checkpoint cutover has a nonempty WAL inventory")
    }

    pub(in crate::physical_runtime::durability) fn note_checkpoint_boundary(
        &mut self,
        boundary_lsn: u64,
    ) {
        self.state.last_checkpoint_boundary_lsn =
            self.state.last_checkpoint_boundary_lsn.max(boundary_lsn);
    }

    pub(in crate::physical_runtime::durability) fn reclamation_plan(
        &self,
        publication: &crate::physical_runtime::durability::NamespaceDurableCheckpointPublication,
        truncation: crate::physical_runtime::durability::WalTruncationBound,
    ) -> Result<
        super::reclamation::PhysicalWalReclamationPlan,
        super::reclamation::PhysicalWalReclamationEligibilityDenial,
    > {
        super::reclamation::plan_reclamation(&self.state, publication, truncation)
    }
}
