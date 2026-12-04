//! Ownership edges affected by a lifecycle choice, selected before drafting.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::lineage::LineageRecordTarget;

use super::draft::DraftBasis;
use super::naming::NamingDraft;
use super::opened_sides::OpenedSides;
use super::regions::TouchedRecords;
use super::resolution::WorthQueryResolvedSide as Side;
use super::resolution_choice::WorthQueryLifecycleResolution as Choice;
use super::WorthQueryBranchMergeDenial as Denial;

#[derive(Default)]
pub(super) struct OwnedRestorations {
    /// Parents selected by a child's explicit request to restore ancestors.
    pub(super) parents: BTreeMap<EntityId, Side>,
    /// Restoring a child must restore its ownership edge from the same side.
    pub(super) edges: BTreeMap<RelationId, Side>,
}

impl OwnedRestorations {
    pub(super) fn select(
        basis: &DraftBasis<'_>,
        sides: &OpenedSides<'_, '_>,
        touched: &TouchedRecords,
        naming: &NamingDraft,
    ) -> Result<Self, Denial> {
        let mut restore = Self::default();
        let mut queue = VecDeque::new();
        for (child, choice) in basis.resolutions.lifecycle_choices() {
            if choice == Choice::AcceptDelete
                || naming.choice(LineageRecordTarget::Entity(child)).is_some()
            {
                continue;
            }
            let on_target = sides.target.entity(child)?.is_some();
            let side = if on_target {
                Side::Target
            } else {
                Side::Source
            };
            queue.push_back((
                child,
                side,
                choice == Choice::KeepModifiedAndRestoreAncestors,
            ));
        }
        if queue.is_empty() {
            return Ok(restore);
        }
        // An installed owned edge points from child to parent. These edges are
        // in the touched set when a side deletes their child or parent.
        let mut parents = BTreeMap::<_, Vec<_>>::new();
        for &id in &touched.relations {
            let edge = sides.relation_sides(id)?;
            for (side, state) in [(Side::Target, edge.target), (Side::Source, edge.source)] {
                if let Some(state) = state
                    && basis.layout.is_owned_relation_kind(state.kind)
                {
                    parents
                        .entry((state.from, side.code()))
                        .or_default()
                        .push((id, state.to));
                }
            }
        }
        let mut visited = BTreeSet::new();
        while let Some((child, side, ancestors)) = queue.pop_front() {
            if !visited.insert((child, side.code(), ancestors)) {
                continue;
            }
            for &(edge, parent) in parents.get(&(child, side.code())).into_iter().flatten() {
                if restore
                    .edges
                    .insert(edge, side)
                    .is_some_and(|prior| prior != side)
                {
                    return Err(Denial::OwnedParentMissing);
                }
                if ancestors
                    && basis.resolutions.lifecycle(parent).is_none()
                    && naming.choice(LineageRecordTarget::Entity(parent)).is_none()
                {
                    if restore
                        .parents
                        .insert(parent, side)
                        .is_some_and(|prior| prior != side)
                    {
                        return Err(Denial::OwnedParentMissing);
                    }
                    queue.push_back((parent, side, true));
                }
            }
        }
        Ok(restore)
    }
}
