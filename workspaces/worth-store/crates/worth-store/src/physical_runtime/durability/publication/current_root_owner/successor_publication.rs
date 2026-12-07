//! The one place the owner's root on media advances.
//!
//! Every live publication that puts a new root on media hands its
//! [`SuccessorRootTransition`] here with the namespace synchronization
//! evidence for it. The transition materializes only against that evidence,
//! and only over the owner's current materialized root: a successor built on
//! a superseded base is refused before any state changes.

use worth_store_physical_format::{DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest};

use super::PhysicalCurrentRootState;
use crate::physical_runtime::durability::{
    MaterializedRoot, PhysicalRootNamespaceDurabilityEvidence, RetainedPhysicalRoot,
    SuccessorRootTransition, SuccessorRootTransitionDenial,
};

/// What the materialized successor does to the committed root.
pub(super) enum SuccessorPublication {
    /// A root-replacing cutover: the committed root is the materialized base,
    /// and the successor replaces both.
    ReplaceCommitted {
        free_space: DurableFreeSpaceManifestHeader,
    },
    /// A checkpoint collapse of the committed chain: the committed root
    /// already reads the successor (or a later root built on it), so only
    /// the materialized root advances.
    MaterializeCommittedPrefix,
}

impl PhysicalCurrentRootState {
    /// A root-replacing cutover: one delta, `source -> successor`, over the
    /// materialized root, which is also the committed root.
    pub(super) fn publish_replacing_successor(
        &mut self,
        source: &DurablePhysicalRootManifest,
        successor: DurablePhysicalRootManifest,
        free_space: DurableFreeSpaceManifestHeader,
        evidence: PhysicalRootNamespaceDurabilityEvidence,
    ) -> Result<MaterializedRoot, SuccessorRootTransitionDenial> {
        let mut transition = SuccessorRootTransition::from_materialized(&self.durable_root);
        transition.apply_delta(source, successor)?;
        self.materialize_and_publish(
            transition,
            SuccessorPublication::ReplaceCommitted { free_space },
            evidence,
        )
    }

    pub(super) fn materialize_and_publish(
        &mut self,
        transition: SuccessorRootTransition,
        publication: SuccessorPublication,
        evidence: PhysicalRootNamespaceDurabilityEvidence,
    ) -> Result<MaterializedRoot, SuccessorRootTransitionDenial> {
        let successor = transition.materialize(evidence.synchronized_lineage())?;
        if successor.base() != &self.durable_root {
            return Err(SuccessorRootTransitionDenial::BaseSuperseded);
        }
        if matches!(publication, SuccessorPublication::ReplaceCommitted { .. })
            && !self.committed_root_published()
        {
            return Err(SuccessorRootTransitionDenial::CommittedRootUnpublished);
        }
        let (root, retained) = successor.into_parts();
        self.previous_root = Some(RetainedPhysicalRoot::from_manifest(retained));
        if let SuccessorPublication::ReplaceCommitted { free_space } = publication {
            self.select_committed(root.manifest().clone(), free_space);
        }
        self.durable_root = root.clone();
        self.publish_committed_snapshot();
        Ok(root)
    }
}
