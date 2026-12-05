//! A commit's parents with the topological generation they give it.
use crate::durability::{DurableWorldHead, WorldMovementRole, WorldMovementSource};
use crate::history::CompositeCommitParent;
use crate::identity::readmission::readmit_commit;
use crate::identity::{CompositeCommitIdentity, RuntimeWorldOwnerIdentity};
use worth_runtime_world_history_dag::facade::successor_generation;

use super::{DirectedPatch, MergeParents, OrdinaryParent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompositeCommitAncestry {
    parent: CompositeCommitParent,
    generation: u64,
    /// Out of line, so a commit that uses no patch is no larger for it.
    patch: Option<Box<DirectedPatch>>,
}

impl CompositeCommitAncestry {
    pub(crate) const fn root() -> Self {
        Self {
            parent: CompositeCommitParent::Root,
            generation: 0,
            patch: None,
        }
    }

    /// `None` once generations are exhausted.
    pub(crate) fn ordinary(parent: CompositeCommitIdentity, generation: u64) -> Option<Self> {
        Some(Self {
            generation: successor_generation(generation, None)?,
            parent: CompositeCommitParent::Ordinary(OrdinaryParent::new(parent)),
            patch: None,
        })
    }

    pub(crate) fn merge(
        parents: MergeParents,
        mainline_generation: u64,
        source_generation: u64,
    ) -> Option<Self> {
        Some(Self {
            generation: successor_generation(mainline_generation, Some(source_generation))?,
            parent: CompositeCommitParent::Merge(parents),
            patch: None,
        })
    }

    /// The same ordinary ancestry, using `patch`.
    pub(crate) fn using(mut self, patch: Option<DirectedPatch>) -> Self {
        self.patch = patch.map(Box::new);
        self
    }

    /// The ancestry a durable movement recorded. Recovery admitted its records,
    /// so the parents exist; their generations must still agree.
    pub(crate) fn recorded(
        owner: RuntimeWorldOwnerIdentity,
        expected: &DurableWorldHead,
        source: Option<WorldMovementSource>,
    ) -> Option<Self> {
        let mainline = readmit_commit(owner, expected.commit)?;
        let Some(source) = source else {
            return Self::ordinary(mainline, expected.commit_generation);
        };
        let commit = readmit_commit(owner, source.commit)?;
        match source.role {
            WorldMovementRole::Merged => {
                let parents = MergeParents::admit(owner, &mainline, &commit, true).ok()?;
                Self::merge(
                    parents,
                    expected.commit_generation,
                    source.commit_generation,
                )
            }
            WorldMovementRole::Patched {
                parent,
                edge,
                direction,
            } => {
                let patch = DirectedPatch {
                    commit,
                    parent: readmit_commit(owner, parent)?,
                    edge,
                    direction,
                };
                let ancestry = Self::ordinary(mainline, expected.commit_generation)?;
                Some(ancestry.using(Some(patch)))
            }
        }
    }

    pub(crate) const fn parent(&self) -> &CompositeCommitParent {
        &self.parent
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn patch(&self) -> Option<&DirectedPatch> {
        self.patch.as_deref()
    }

    /// Commits beside the mainline that stay retained, and unfolded, for as
    /// long as this one is: a merge's source, or both ends of a patch's edge.
    pub(crate) fn kept(&self) -> impl Iterator<Item = &CompositeCommitIdentity> {
        let edge = self.patch().map(|patch| [&patch.commit, &patch.parent]);
        let merged = self.parent.merged_source();
        merged.into_iter().chain(edge.into_iter().flatten())
    }

    /// Whether the commit's own change is not all its own events, or is named
    /// by them exactly, so no other commit's change may be folded into it.
    pub(crate) fn takes_no_fold(&self) -> bool {
        self.patch.is_some() || self.parent.merged_source().is_some()
    }
}
