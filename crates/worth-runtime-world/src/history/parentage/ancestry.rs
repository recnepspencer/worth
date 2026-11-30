//! A commit's parents with the topological generation they give it.
use crate::durability::{DurableWorldHead, WorldMergeSource};
use crate::history::dag::successor_generation;
use crate::history::CompositeCommitParent;
use crate::identity::readmission::readmit_commit;
use crate::identity::{CompositeCommitIdentity, RuntimeWorldOwnerIdentity};

use super::{MergeParents, OrdinaryParent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompositeCommitAncestry {
    parent: CompositeCommitParent,
    generation: u64,
}

impl CompositeCommitAncestry {
    pub(crate) const fn root() -> Self {
        Self {
            parent: CompositeCommitParent::Root,
            generation: 0,
        }
    }

    /// `None` once generations are exhausted.
    pub(crate) fn ordinary(parent: CompositeCommitIdentity, generation: u64) -> Option<Self> {
        Some(Self {
            generation: successor_generation(generation, None)?,
            parent: CompositeCommitParent::Ordinary(OrdinaryParent::new(parent)),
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
        })
    }

    /// The ancestry a durable movement recorded. Recovery admitted its records,
    /// so the parents exist; their generations must still agree.
    pub(crate) fn recorded(
        owner: RuntimeWorldOwnerIdentity,
        expected: &DurableWorldHead,
        merge: Option<WorldMergeSource>,
    ) -> Option<Self> {
        let mainline = readmit_commit(owner, expected.commit)?;
        let Some(source) = merge else {
            return Self::ordinary(mainline, expected.commit_generation);
        };
        let parents = MergeParents::admit(
            owner,
            &mainline,
            &readmit_commit(owner, source.commit)?,
            true,
        )
        .ok()?;
        Self::merge(
            parents,
            expected.commit_generation,
            source.commit_generation,
        )
    }

    pub(crate) const fn parent(&self) -> &CompositeCommitParent {
        &self.parent
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }
}
