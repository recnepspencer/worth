//! The fuzzy Store checkpoints maintenance passes complete.
//!
//! Arena evacuation finalizes copies across them, and sealed-page repacking
//! completes one before vacating a generation the retained recovery horizon
//! does not cover. Every completed one advances that horizon, so a later
//! repack of a generation it covers needs none, and becomes the covering
//! witness the next reclaim pass starts from.

use super::evacuation::fresh_material;
use super::ServingPhysicalRuntime;
use crate::physical_runtime::executor::MaintenanceScope;
use crate::physical_runtime::{
    CompletedPhysicalCheckpoint, PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey,
    PhysicalCheckpointOutcome, PhysicalCheckpointRequest,
};
use worth_proof::TransitionOutcome;

impl ServingPhysicalRuntime {
    /// A completed fuzzy Store checkpoint, or `None` when it did not
    /// complete. Only a maintenance pass completes one: it observes the
    /// scope's interruption, so the funding request's cancellation or
    /// deadline ends it instead of a wait past them.
    pub(super) fn maintenance_checkpoint(
        &self,
        scope: &MaintenanceScope<'_>,
    ) -> Option<CompletedPhysicalCheckpoint> {
        let parts = self.admit_parts().ok()?;
        let interruption = scope.interruption();
        if interruption.is_some_and(|view| view.check_live().is_err()) {
            return None;
        }
        let request = PhysicalCheckpointRequest::fuzzy(
            PhysicalCheckpointIdempotencyKey::new(fresh_material(b"arenaevk")),
            PhysicalCheckpointDeadline::after_milliseconds(30_000)
                .expect("maintenance checkpoint deadline is nonzero"),
        );
        let TransitionOutcome::Success(handle) = self
            .checkpoints()
            .start_observing(request, interruption.cloned())
            .into_raw()
        else {
            return None;
        };
        match handle.wait() {
            PhysicalCheckpointOutcome::Completed(completed) => {
                let publication = &parts.publication;
                publication.note_maintenance_checkpoint(&completed);
                publication.retain_covering_checkpoint(&completed);
                Some(completed)
            }
            PhysicalCheckpointOutcome::ProvenNoEffect(_)
            | PhysicalCheckpointOutcome::Indeterminate(_) => None,
        }
    }
}
