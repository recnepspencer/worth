use super::{
    WorthQueryOrderedIndexDomain, WorthQueryOrderedIndexNode, WorthQueryOrderedIndexSources,
};
use std::cmp::Ordering;
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use crate::facade::primary_graph::{
    WorthQueryManagedIndexControl, WorthQueryManagedIndexNodeId, WorthQueryManagedIndexNodeWriter,
    WorthQueryManagedIndexProviderStop, WorthQueryManagedIndexSourceRows,
    WorthQueryManagedIndexSourceSlot, WorthQueryManagedIndexStop,
};

use worth_relational::facade::{identity::EntityId, indexes::fold_copy_summaries};
type Stop<D> = WorthQueryManagedIndexProviderStop<D>;
type Node<D> = WorthQueryOrderedIndexNode<D>;

/// Folds `[left, own, right]` summaries in canonical order using `domain.combine_summaries`.
/// Used identically by tree maintenance and Query's postorder `merge_summaries` verifier.
/// Complexity: O(1) combine calls (at most 2).
pub(super) fn fold_summaries<S, I, D>(
    domain: &D,
    parts: [Option<&D::Summary>; 3],
    sources: &WorthQueryOrderedIndexSources<'_, '_, S, I>,
    control: &WorthQueryManagedIndexControl<'_>,
) -> Result<D::Summary, Stop<D::Denial>>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    D: WorthQueryOrderedIndexDomain<S, I>,
{
    fold_copy_summaries(
        parts,
        |work| control.checkpoint(work).map_err(Into::into),
        |left, right| domain.combine_summaries(left, right, sources, control),
    )?
    .ok_or_else(|| {
        control
            .refuse(WorthQueryManagedIndexStop::SummaryUnavailable)
            .into()
    })
}

pub(super) struct TreeContext<'call, 'source, 'node, 'control, S, I, D>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    D: WorthQueryOrderedIndexDomain<S, I>,
{
    sources: &'call WorthQueryManagedIndexSourceRows<'source, S, I>,
    nodes: &'call mut WorthQueryManagedIndexNodeWriter<'node, Node<D::Summary>>,
    domain: &'call D,
    control: &'call WorthQueryManagedIndexControl<'control>,
}

impl<'call, 'source, 'node, 'control, S, I, D> TreeContext<'call, 'source, 'node, 'control, S, I, D>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    D: WorthQueryOrderedIndexDomain<S, I>,
{
    pub(super) fn new(
        sources: &'call WorthQueryManagedIndexSourceRows<'source, S, I>,
        nodes: &'call mut WorthQueryManagedIndexNodeWriter<'node, Node<D::Summary>>,
        domain: &'call D,
        control: &'call WorthQueryManagedIndexControl<'control>,
    ) -> Self {
        Self {
            sources,
            nodes,
            domain,
            control,
        }
    }

    pub(super) fn insert(
        &mut self,
        root: Option<WorthQueryManagedIndexNodeId>,
        slot: WorthQueryManagedIndexSourceSlot,
    ) -> Result<WorthQueryManagedIndexNodeId, Stop<D::Denial>> {
        let row = self.sources.get(slot)?;
        let entity = row.entity_id();
        let summary = self.domain.source_summary(slot, row, self.control)?;
        let node = Node {
            source: slot,
            entity,
            priority: priority(entity),
            children: [None; 2],
            own: summary,
            summary,
        };
        self.insert_at(root, node, 0)
    }

    pub(super) fn remove(
        &mut self,
        root: Option<WorthQueryManagedIndexNodeId>,
        slot: WorthQueryManagedIndexSourceSlot,
    ) -> Result<Option<WorthQueryManagedIndexNodeId>, Stop<D::Denial>> {
        let entity = self.sources.get(slot)?.entity_id();
        self.remove_at(root, slot, entity, 0)
    }

    fn insert_at(
        &mut self,
        root: Option<WorthQueryManagedIndexNodeId>,
        inserted: Node<D::Summary>,
        depth: u32,
    ) -> Result<WorthQueryManagedIndexNodeId, Stop<D::Denial>> {
        self.check_depth(depth)?;
        let Some(id) = root else {
            return Ok(self.nodes.push(inserted)?);
        };
        let mut node = *self.nodes.get(id)?;
        let side = match self.compare(inserted.source, inserted.entity, &node)? {
            Ordering::Less => 0,
            Ordering::Greater => 1,
            Ordering::Equal => {
                return Err(self.control.refuse(WorthQueryManagedIndexStop::DuplicateSourceSlot).into());
            }
        };
        let child = self.insert_at(node.children[side], inserted, depth + 1)?;
        let mut raised = *self.nodes.get(child)?;
        if raised.heap_key() < node.heap_key() {
            node.children[side] = raised.children[1 - side];
            self.refresh(id, node)?;
            raised.children[1 - side] = Some(id);
            self.refresh(child, raised)?;
            Ok(child)
        } else {
            node.children[side] = Some(child);
            self.refresh(id, node)?;
            Ok(id)
        }
    }

    fn remove_at(
        &mut self,
        root: Option<WorthQueryManagedIndexNodeId>,
        slot: WorthQueryManagedIndexSourceSlot,
        entity: EntityId,
        depth: u32,
    ) -> Result<Option<WorthQueryManagedIndexNodeId>, Stop<D::Denial>> {
        self.check_depth(depth)?;
        let id = root.ok_or_else(|| self.control.refuse(WorthQueryManagedIndexStop::SourceStructureIncomplete))?;
        let mut node = *self.nodes.get(id)?;
        let side = match self.compare(slot, entity, &node)? {
            Ordering::Less => 0,
            Ordering::Greater => 1,
            Ordering::Equal => {
                self.nodes.remove(id)?;
                return self.join(node.children, depth + 1);
            }
        };
        node.children[side] = self.remove_at(node.children[side], slot, entity, depth + 1)?;
        self.refresh(id, node)?;
        Ok(Some(id))
    }

    fn join(
        &mut self,
        children: [Option<WorthQueryManagedIndexNodeId>; 2],
        depth: u32,
    ) -> Result<Option<WorthQueryManagedIndexNodeId>, Stop<D::Denial>> {
        self.check_depth(depth)?;
        let [Some(left), Some(right)] = children else {
            return Ok(children[0].or(children[1]));
        };
        let left_node = *self.nodes.get(left)?;
        let right_node = *self.nodes.get(right)?;
        let (id, mut root, side, remaining) = if left_node.heap_key() < right_node.heap_key() {
            (left, left_node, 1, [left_node.children[1], Some(right)])
        } else {
            (right, right_node, 0, [Some(left), right_node.children[0]])
        };
        root.children[side] = self.join(remaining, depth + 1)?;
        self.refresh(id, root)?;
        Ok(Some(id))
    }

    fn compare(
        &self,
        slot: WorthQueryManagedIndexSourceSlot,
        entity: EntityId,
        node: &Node<D::Summary>,
    ) -> Result<Ordering, Stop<D::Denial>> {
        if entity == node.entity {
            return Ok(Ordering::Equal);
        }
        Ok(self.domain.compare_rows(
            self.sources.get(slot)?,
            self.sources.get(node.source)?,
            self.control,
        )?.then_with(|| entity.cmp(&node.entity)))
    }

    fn refresh(
        &mut self,
        id: WorthQueryManagedIndexNodeId,
        mut node: Node<D::Summary>,
    ) -> Result<(), Stop<D::Denial>> {
        let [left, right] = node.children;
        let left = left.map(|id| self.nodes.get(id).map(|node| *node.summary())).transpose()?;
        let right = right.map(|id| self.nodes.get(id).map(|node| *node.summary())).transpose()?;
        node.summary = fold_summaries(
            self.domain,
            [left.as_ref(), Some(&node.own), right.as_ref()],
            &WorthQueryOrderedIndexSources::from_rows(self.sources),
            self.control,
        )?;
        Ok(self.nodes.replace(id, node)?)
    }

    fn check_depth(&self, depth: u32) -> Result<(), Stop<D::Denial>> {
        self.control.checkpoint(1)?;
        if depth > 2 * usize::BITS {
            return Err(self.control.refuse(WorthQueryManagedIndexStop::SourceStructureCycle).into());
        }
        Ok(())
    }
}

// A fixed permutation of the entity coordinates spreads adjacent allocated IDs.
// Full entity identity breaks priority collisions and makes shape history-independent.
fn priority(entity: EntityId) -> u64 {
    let namespace = u64::from(entity.partition_value()) << 32 | u64::from(entity.generation_value());
    mix(entity.local_slot_value() ^ mix(namespace))
}

fn mix(mut word: u64) -> u64 {
    word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    word ^ (word >> 31)
}
