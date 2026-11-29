//! Treap node carrier and region-confined genuine Source row lookup.

use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use crate::facade::primary_graph::{
    WorthQueryManagedIndexControl, WorthQueryManagedIndexNodeId, WorthQueryManagedIndexNodes,
    WorthQueryManagedIndexSourceRow, WorthQueryManagedIndexSourceRows,
    WorthQueryManagedIndexSourceSlot, WorthQueryManagedIndexStop,
    WorthQueryManagedIndexSummarySources,
};

use worth_relational::facade::identity::EntityId;

/// Opaque node retained in Query's checked binary source tree.
#[derive(Debug)]
pub struct WorthQueryOrderedIndexNode<Summary> {
    pub(super) source: WorthQueryManagedIndexSourceSlot,
    pub(super) entity: EntityId,
    pub(super) priority: u64,
    pub(super) children: [Option<WorthQueryManagedIndexNodeId>; 2],
    pub(super) own: Summary,
    pub(super) summary: Summary,
}

impl<Summary: Copy> Copy for WorthQueryOrderedIndexNode<Summary> {}
impl<Summary: Copy> Clone for WorthQueryOrderedIndexNode<Summary> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Summary> WorthQueryOrderedIndexNode<Summary> {
    pub fn source(&self) -> WorthQueryManagedIndexSourceSlot {
        self.source
    }

    pub fn children(&self) -> [Option<WorthQueryManagedIndexNodeId>; 2] {
        self.children
    }

    pub fn summary(&self) -> &Summary {
        &self.summary
    }

    pub(super) fn heap_key(&self) -> (u64, EntityId) {
        (self.priority, self.entity)
    }
}

/// Borrow the checked tree's pruning summary using the original metered node access.
pub fn root_summary<'tree, Summary: Copy>(
    tree: &'tree WorthQueryManagedIndexNodes<WorthQueryOrderedIndexNode<Summary>>,
    control: &WorthQueryManagedIndexControl<'_>,
) -> Result<Option<&'tree Summary>, WorthQueryManagedIndexStop> {
    control.checkpoint(1)?;
    tree.root()
        .map(|root| {
            tree.get(root, control)
                .map(WorthQueryOrderedIndexNode::summary)
        })
        .transpose()
}

/// Borrowed genuine Source row lookup for summary combination and pruning.
pub struct WorthQueryOrderedIndexSources<'call, 'source, S, I>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
{
    backing: SourcesBacking<'call, 'source, S, I>,
}

enum SourcesBacking<'call, 'source, S, I>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
{
    Rows(&'call WorthQueryManagedIndexSourceRows<'source, S, I>),
    Summary(&'call WorthQueryManagedIndexSummarySources<'call, 'source, S, I>),
}

impl<'call, 'source, S, I> WorthQueryOrderedIndexSources<'call, 'source, S, I>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
{
    pub(crate) fn from_rows(rows: &'call WorthQueryManagedIndexSourceRows<'source, S, I>) -> Self {
        Self {
            backing: SourcesBacking::Rows(rows),
        }
    }

    pub(crate) fn from_summary(
        sources: &'call WorthQueryManagedIndexSummarySources<'call, 'source, S, I>,
    ) -> Self {
        Self {
            backing: SourcesBacking::Summary(sources),
        }
    }

    /// Resolves a genuine source slot confined to the active checked region.
    pub fn get(
        &self,
        slot: WorthQueryManagedIndexSourceSlot,
    ) -> Result<WorthQueryManagedIndexSourceRow<'_, S, I>, WorthQueryManagedIndexStop> {
        match &self.backing {
            SourcesBacking::Rows(rows) => rows.get(slot),
            SourcesBacking::Summary(sources) => sources.get(slot),
        }
    }
}
