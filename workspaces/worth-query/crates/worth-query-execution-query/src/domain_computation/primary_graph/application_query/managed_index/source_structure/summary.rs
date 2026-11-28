//! Recompute pure summaries from actual Source support and already qualified children.
use super::super::{
    invocation::provider_result, WorthQueryManagedIndexNodes, WorthQueryManagedIndexProvider,
    WorthQueryManagedIndexSourceRows, WorthQueryManagedIndexWorkDenial as Denial,
};
use super::*;
use worth_query_declaration::facade::{
    application_query::*, application_schema::ApplicationSchema,
};

use worth_relational::facade::indexes::{verify_checked_summaries, CheckedSummarySourceTree};

struct SummaryCut<'a> {
    tree: &'a SourceTree,
    affected: Option<&'a Map<usize, ()>>,
    control: &'a Control<'a>,
}

impl CheckedSummarySourceTree for SummaryCut<'_> {
    type Error = Denial;

    fn root(&self) -> Option<usize> {
        self.tree.root()
    }

    fn parent(&self, node: usize) -> Result<Option<usize>, Denial> {
        Ok(self.tree.parent(node, self.control)?)
    }

    fn children(&self, node: usize) -> Result<[Option<usize>; 2], Denial> {
        Ok(self.tree.region(node, self.control)?.children)
    }

    fn includes(&self, node: usize) -> Result<bool, Denial> {
        if let Some(affected) = self.affected {
            maps::lookup(self.control, affected.len(), size_of::<usize>())?;
            return Ok(affected.contains_key(&node));
        }
        Ok(true)
    }

    fn checkpoint(&self, work: u64) -> Result<(), Denial> {
        if work == 0 {
            self.control.poll()?;
        } else {
            self.control.checkpoint(work)?;
        }
        Ok(())
    }

    fn incomplete_traversal(&self) -> Denial {
        self.control.refuse(Stop::IncompleteTraversal).into()
    }

    fn summary_mismatch(&self) -> Denial {
        self.control.refuse(Stop::SummaryMismatch).into()
    }
}

pub fn qualify<S, I, P>(
    execution: &ExecutionRequest<'_, '_>,
    provider: &P,
    source: &WorthQueryManagedIndexSourceRows<'_, S, I>,
    nodes: &WorthQueryManagedIndexNodes<P::Node>,
    tree: &SourceTree,
    affected: Option<&Map<usize, ()>>,
    control: &Control<'_>,
) -> Result<(), Denial>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    let context = SummaryContext::new(tree, source, control);
    verify_checked_summaries(
        &SummaryCut {
            tree,
            affected,
            control,
        },
        |ordinal| {
            let region = tree.region(ordinal, control)?;
            let node = nodes
                .node_at_ordinal(ordinal, control)?
                .ok_or_else(|| control.refuse(Stop::SourceStructureIncomplete))?;
            let own = if let Some(slot) = region.source {
                Some(provider_result(
                    execution,
                    control,
                    provider.source_summary(slot, source.get(slot)?, control),
                )?)
            } else {
                None
            };
            let mut parts = [own.as_ref(), None, None];
            for (position, child) in region.children.into_iter().enumerate() {
                if let Some(child) = child {
                    let child = nodes
                        .node_at_ordinal(child, control)?
                        .ok_or_else(|| control.refuse(Stop::SourceStructureIncomplete))?;
                    parts[position + 1] = Some(provider_result(
                        execution,
                        control,
                        provider.node_summary(child, control),
                    )?);
                }
            }
            let sources = WorthQueryManagedIndexSummarySources::new(&context, ordinal);
            let expected = provider_result(
                execution,
                control,
                provider.merge_summaries(parts, &sources, control),
            )?;
            let actual = provider_result(execution, control, provider.node_summary(node, control))?;
            Ok((expected, actual))
        },
    )
}
