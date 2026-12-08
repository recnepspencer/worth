use std::sync::Arc;

use super::{RecordPublicationDirector, RecordPublicationResidueObservation};

pub(in crate::physical_runtime) struct RecordPublicationTerminalState {
    pub(in crate::physical_runtime) flush_failed: bool,
    pub(in crate::physical_runtime) residue: RecordPublicationResidueObservation,
    pub(in crate::physical_runtime) mutations:
        crate::physical_runtime::durability::PhysicalMutationTerminalState,
    pub(in crate::physical_runtime) roots: crate::physical_runtime::PhysicalRecoveryRootBasis,
    pub(in crate::physical_runtime) wal_tail: crate::physical_runtime::PhysicalRecoveryWalTail,
    pub(in crate::physical_runtime) wal_observation:
        crate::physical_runtime::PhysicalWalObservation,
    pub(in crate::physical_runtime) performance_witness:
        worth_store_physical_format::StorePhysicalBoundaryWitness,
}

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn retention_checkpoint_due(&self) -> bool {
        self.checkpoints.retention_due(&self.roots)
    }

    pub(in crate::physical_runtime) fn stop_and_extract(
        director: Arc<Self>,
        stop: crate::physical_runtime::work::PhysicalWorkStopKind,
    ) -> RecordPublicationTerminalState {
        let mutations = director.roots.mutations.stop_and_drain();
        // A clean close publishes every WAL-first commit, so the recovery
        // hand-off root is the committed root. An abort leaves them to redo.
        let flush_failed = if matches!(
            stop,
            crate::physical_runtime::work::PhysicalWorkStopKind::Close
        ) {
            let flush_failed = director.publish_committed_chain().is_err();
            // Read protection is closed: no reader is left for held frames.
            director.roots.root_owner.release_superseded_frames(None);
            flush_failed
        } else {
            false
        };
        // Serving has stopped: frames a failed collapse parked for the
        // committed root's readers are released without any media effect.
        director.roots.root_owner.discard_unpublished_frames();
        let director = Arc::try_unwrap(director)
            .unwrap_or_else(|_| unreachable!("submission capabilities retain only weak authority"));
        let wal_tail = director.roots.wal.recovery_tail();
        let wal_observation = director.roots.wal.observation();
        let performance_witness = director.roots.durability_policy_basis.physical_witness();
        let roots = director.roots.root_owner.into_recovery_root_basis();
        RecordPublicationTerminalState {
            flush_failed,
            residue: director.roots.residue,
            mutations,
            roots,
            wal_tail,
            wal_observation,
            performance_witness,
        }
    }
}
