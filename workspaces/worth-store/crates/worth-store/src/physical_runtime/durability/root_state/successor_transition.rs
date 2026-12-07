//! The one canonical transition from a materialized root to its successor.
//!
//! Live checkpoint publication of the committed chain and every live
//! root-replacing maintenance cutover (repack, retirement, manifest-residue
//! reclaim, tier epoch) build their successor here, from the materialized
//! root they started on and the physical root deltas they applied. In-process
//! recovery replays its WAL tail through the same builder.
//!
//! The builder validates lineage before any publication: each delta starts
//! from the previous successor and advances the generation, and the retained
//! predecessor lies inside the lineage. The successor becomes a
//! [`MaterializedRoot`] only once namespace synchronization evidence names
//! exactly that successor and its retained predecessor.

use worth_store_physical_format::DurablePhysicalRootManifest;

use super::{MaterializedRoot, SynchronizedRootLineage};

/// A successor root under construction over one materialized base.
pub(in crate::physical_runtime) struct SuccessorRootTransition {
    base: MaterializedRoot,
    successor: Option<DurablePhysicalRootManifest>,
    retained: DurablePhysicalRootManifest,
}

/// A successor whose manifest, data and selector are synchronized on media,
/// still bound to the base it was built on: publishing it requires that base
/// to be the owner's materialized root.
pub(in crate::physical_runtime) struct MaterializedSuccessor {
    base: MaterializedRoot,
    root: MaterializedRoot,
    retained: DurablePhysicalRootManifest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum SuccessorRootTransitionDenial {
    /// A delta does not start from the transition's current successor.
    DeltaSourceIsNotSuccessor,
    /// A delta does not advance the root generation.
    GenerationNotAdvanced,
    /// The retained predecessor is below the base or not below the successor.
    RetainedOutsideLineage,
    /// No delta was applied, so there is no successor to materialize.
    NoSuccessor,
    /// The namespace synchronization evidence names another root.
    EvidenceMismatch,
    /// The owner's materialized root is no longer this transition's base.
    BaseSuperseded,
    /// The owner's committed root carries deltas this transition replaces.
    CommittedRootUnpublished,
}

impl SuccessorRootTransition {
    pub(in crate::physical_runtime) fn from_materialized(base: &MaterializedRoot) -> Self {
        Self {
            retained: base.manifest().clone(),
            base: base.clone(),
            successor: None,
        }
    }

    /// The root the next delta must start from.
    fn tip(&self) -> &DurablePhysicalRootManifest {
        self.successor.as_ref().unwrap_or(self.base.manifest())
    }

    /// Applies one physical root delta, `source -> successor`. The source
    /// becomes the retained predecessor unless one is chosen explicitly.
    pub(in crate::physical_runtime) fn apply_delta(
        &mut self,
        source: &DurablePhysicalRootManifest,
        successor: DurablePhysicalRootManifest,
    ) -> Result<(), SuccessorRootTransitionDenial> {
        if source != self.tip() {
            return Err(SuccessorRootTransitionDenial::DeltaSourceIsNotSuccessor);
        }
        if successor.generation() <= source.generation() {
            return Err(SuccessorRootTransitionDenial::GenerationNotAdvanced);
        }
        self.retained = source.clone();
        self.successor = Some(successor);
        Ok(())
    }

    /// Retains `retained` as the successor's predecessor on media: a chain
    /// collapse writes no unpinned intermediate root, so its predecessor is
    /// the last written root below the successor, or the base itself.
    pub(in crate::physical_runtime) fn retain_predecessor(
        &mut self,
        retained: DurablePhysicalRootManifest,
    ) -> Result<(), SuccessorRootTransitionDenial> {
        if retained.generation() < self.base.generation()
            || retained.generation() >= self.tip().generation()
        {
            return Err(SuccessorRootTransitionDenial::RetainedOutsideLineage);
        }
        self.retained = retained;
        Ok(())
    }

    /// Materializes the successor once namespace synchronization made
    /// `synchronized` durable: it must name the successor as the current
    /// generation and the retained predecessor as its source.
    pub(in crate::physical_runtime) fn materialize(
        self,
        synchronized: SynchronizedRootLineage,
    ) -> Result<MaterializedSuccessor, SuccessorRootTransitionDenial> {
        let successor = self
            .successor
            .ok_or(SuccessorRootTransitionDenial::NoSuccessor)?;
        if synchronized.current_generation != successor.generation()
            || synchronized.source_generation != self.retained.generation()
        {
            return Err(SuccessorRootTransitionDenial::EvidenceMismatch);
        }
        Ok(MaterializedSuccessor {
            base: self.base,
            root: MaterializedRoot::synchronized_successor(successor),
            retained: self.retained,
        })
    }
}

impl MaterializedSuccessor {
    pub(in crate::physical_runtime) const fn base(&self) -> &MaterializedRoot {
        &self.base
    }

    pub(in crate::physical_runtime) fn into_parts(
        self,
    ) -> (MaterializedRoot, DurablePhysicalRootManifest) {
        (self.root, self.retained)
    }
}

#[cfg(test)]
#[path = "tests/successor_transition.rs"]
mod tests;
