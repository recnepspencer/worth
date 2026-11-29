//! Checked AVL node carrier and region-confined genuine Source row lookup.

use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryManagedIndexControl, WorthQueryManagedIndexNodeId, WorthQueryManagedIndexNodes,
    WorthQueryManagedIndexSourceRow, WorthQueryManagedIndexSourceRows,
    WorthQueryManagedIndexSourceSlot, WorthQueryManagedIndexStop,
    WorthQueryManagedIndexSummarySources,
};

/// Opaque AVL node retained in Query's checked binary source tree.
pub type WorthQueryOrderedIndexNode<Summary> = worth_relational::facade::indexes::AugmentedNode<
    WorthQueryManagedIndexNodeId,
    WorthQueryManagedIndexSourceSlot,
    Summary,
>;

/// Borrow the checked tree's pruning summary using the original metered node access.
pub fn root_summary<'tree, Summary: Copy>(
    tree: &'tree WorthQueryManagedIndexNodes<WorthQueryOrderedIndexNode<Summary>>,
    control: &WorthQueryManagedIndexControl<'_>,
) -> Result<Option<&'tree Summary>, WorthQueryManagedIndexStop> {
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
