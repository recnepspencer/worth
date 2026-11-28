use super::{
    WorthQueryOrderedIndexDomain, WorthQueryOrderedIndexNode, WorthQueryOrderedIndexSources,
};
use std::cmp::Ordering;
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryManagedIndexControl, WorthQueryManagedIndexNodeId, WorthQueryManagedIndexNodeWriter,
    WorthQueryManagedIndexProviderStop, WorthQueryManagedIndexSourceRows,
    WorthQueryManagedIndexSourceSlot, WorthQueryManagedIndexStop,
};

use worth_relational::facade::indexes::{
    augment_insert, augment_remove, fold_copy_summaries, AugmentedTreeEdit, AugmentedTreeFault,
};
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
        let summary = self
            .domain
            .source_summary(slot, self.sources.get(slot)?, self.control)?;
        augment_insert(self, root, slot, summary)
    }

    pub(super) fn remove(
        &mut self,
        root: Option<WorthQueryManagedIndexNodeId>,
        slot: WorthQueryManagedIndexSourceSlot,
    ) -> Result<Option<WorthQueryManagedIndexNodeId>, Stop<D::Denial>> {
        augment_remove(self, root, slot)
    }
}

impl<S, I, D> AugmentedTreeEdit for TreeContext<'_, '_, '_, '_, S, I, D>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    D: WorthQueryOrderedIndexDomain<S, I>,
{
    type Id = WorthQueryManagedIndexNodeId;
    type Slot = WorthQueryManagedIndexSourceSlot;
    type Summary = D::Summary;
    type Error = Stop<D::Denial>;

    fn checkpoint(&self, work: u64) -> Result<(), Self::Error> {
        Ok(self.control.checkpoint(work)?)
    }

    fn refuse(&self, fault: AugmentedTreeFault) -> Self::Error {
        self.control
            .refuse(match fault {
                AugmentedTreeFault::DepthExceeded => {
                    WorthQueryManagedIndexStop::SourceStructureCycle
                }
                AugmentedTreeFault::MissingNode => {
                    WorthQueryManagedIndexStop::SourceStructureIncomplete
                }
                AugmentedTreeFault::DuplicateSlot => {
                    WorthQueryManagedIndexStop::DuplicateSourceSlot
                }
            })
            .into()
    }

    fn compare(&self, left: Self::Slot, right: Self::Slot) -> Result<Ordering, Self::Error> {
        self.domain.compare_rows(
            self.sources.get(left)?,
            self.sources.get(right)?,
            self.control,
        )
    }

    fn fold(&self, parts: [Option<&Self::Summary>; 3]) -> Result<Self::Summary, Self::Error> {
        fold_summaries(
            self.domain,
            parts,
            &WorthQueryOrderedIndexSources::from_rows(self.sources),
            self.control,
        )
    }

    fn get(&self, id: Self::Id) -> Result<Node<D::Summary>, Self::Error> {
        Ok(*self.nodes.get(id)?)
    }

    fn push(&mut self, node: Node<D::Summary>) -> Result<Self::Id, Self::Error> {
        Ok(self.nodes.push(node)?)
    }

    fn replace(&mut self, id: Self::Id, node: Node<D::Summary>) -> Result<(), Self::Error> {
        Ok(self.nodes.replace(id, node)?)
    }

    fn remove(&mut self, id: Self::Id) -> Result<(), Self::Error> {
        Ok(self.nodes.remove(id)?)
    }
}
