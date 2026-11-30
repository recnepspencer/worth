//! Fold the rows between two keys along the checked tree's two boundary paths.
//!
//! A subtree wholly inside the range contributes its cached summary, so work
//! follows the tree's depth, not the number of rows folded.
use super::super::super::{
    index_fold::IndexRows,
    invocation::provider_result,
    node_backing::ProviderNodeBacking,
    source_structure::{SourceTree, SummaryContext, WorthQueryManagedIndexSummarySources},
    WorthQueryManagedIndexControl as Control, WorthQueryManagedIndexProvider,
    WorthQueryManagedIndexProviderStop as ProviderStop, WorthQueryManagedIndexSourceRows,
    WorthQueryManagedIndexStop as Stop, WorthQueryManagedIndexWorkDenial as Denial,
};
use std::{cmp::Ordering, ops::Bound};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};

/// The child that holds the rows a boundary keeps.
#[derive(Clone, Copy)]
enum Boundary {
    Upper = 0,
    Lower = 1,
}

pub(super) struct KeyRangeFold<'call, 'source, S, I, P>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    execution: &'call ExecutionRequest<'call, 'call>,
    provider: &'call P,
    backing: &'call ProviderNodeBacking<S, I, P>,
    tree: &'call SourceTree,
    source: &'call WorthQueryManagedIndexSourceRows<'source, S, I>,
    context: SummaryContext<'call, 'source, S, I>,
    rows: &'call IndexRows<'call, S, I>,
    control: &'call Control<'source>,
}

impl<'call, 'source, S, I, P> KeyRangeFold<'call, 'source, S, I, P>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    pub(super) fn new(
        execution: &'call ExecutionRequest<'call, 'call>,
        provider: &'call P,
        backing: &'call ProviderNodeBacking<S, I, P>,
        source: &'call WorthQueryManagedIndexSourceRows<'source, S, I>,
        rows: &'call IndexRows<'call, S, I>,
        control: &'call Control<'source>,
    ) -> Result<Self, Denial> {
        let tree = backing
            .structure
            .as_ref()
            .ok_or_else(|| control.refuse(Stop::SourceStructureUnavailable))?;
        Ok(Self {
            execution,
            provider,
            backing,
            tree,
            source,
            context: SummaryContext::new(tree, source, control),
            rows,
            control,
        })
    }

    /// `None` folds no row, as an empty or reversed range does.
    pub(super) fn fold(&self) -> Result<Option<P::Summary>, Denial> {
        let mut next = self.tree.root();
        while let Some(node) = next {
            let children = self.tree.region(node, self.control)?.children;
            if self.excludes(Boundary::Lower, node)? {
                next = children[1];
            } else if self.excludes(Boundary::Upper, node)? {
                next = children[0];
            } else {
                let before = self.boundary(Boundary::Lower, node, children[0])?;
                let after = self.boundary(Boundary::Upper, node, children[1])?;
                return self.merge(node, [self.own(node)?, before, after]);
            }
        }
        Ok(None)
    }

    /// Follow one boundary below `split`, folding outward from it: each kept
    /// node joins with its far subtree on the side nearer the split.
    fn boundary(
        &self,
        boundary: Boundary,
        split: usize,
        mut next: Option<usize>,
    ) -> Result<Option<P::Summary>, Denial> {
        let bounded = match boundary {
            Boundary::Lower => !matches!(self.rows.lower, Bound::Unbounded),
            Boundary::Upper => !matches!(self.rows.upper, Bound::Unbounded),
        };
        if !bounded {
            return next.map(|node| self.cached(node)).transpose();
        }
        let kept = boundary as usize;
        let mut folded = None;
        while let Some(node) = next {
            let children = self.tree.region(node, self.control)?.children;
            if self.excludes(boundary, node)? {
                next = children[kept];
                continue;
            }
            let far = children[kept].map(|node| self.cached(node)).transpose()?;
            let parts = match boundary {
                Boundary::Lower => [self.own(node)?, None, far],
                Boundary::Upper => [self.own(node)?, far, None],
            };
            let part = self.merge(split, parts)?;
            folded = if folded.is_none() {
                part
            } else {
                let parts = match boundary {
                    Boundary::Lower => [None, part, folded],
                    Boundary::Upper => [None, folded, part],
                };
                self.merge(split, parts)?
            };
            next = children[1 - kept];
        }
        Ok(folded)
    }

    fn excludes(&self, boundary: Boundary, node: usize) -> Result<bool, Denial> {
        let bound = match boundary {
            Boundary::Lower => &self.rows.lower,
            Boundary::Upper => &self.rows.upper,
        };
        let (Bound::Included(order) | Bound::Excluded(order)) = bound else {
            return Ok(false);
        };
        // A node without a row has no key to place it by.
        let slot = self
            .tree
            .region(node, self.control)?
            .source
            .ok_or_else(|| self.control.refuse(Stop::SummaryUnavailable))?;
        let order = match order(self.source.get(slot)?, self.control) {
            Ok(order) => order,
            Err(ProviderStop::Controlled(stop)) => return Err(self.control.refuse(stop).into()),
            Err(ProviderStop::Domain(never)) => match never {},
        };
        self.control.poll()?;
        Ok(match order {
            Ordering::Less => matches!(boundary, Boundary::Lower),
            Ordering::Equal => matches!(bound, Bound::Excluded(_)),
            Ordering::Greater => matches!(boundary, Boundary::Upper),
        })
    }

    fn own(&self, node: usize) -> Result<Option<P::Summary>, Denial> {
        self.tree
            .region(node, self.control)?
            .source
            .map(|slot| {
                self.provided(self.provider.source_summary(
                    slot,
                    self.source.get(slot)?,
                    self.control,
                ))
            })
            .transpose()
    }

    fn cached(&self, node: usize) -> Result<P::Summary, Denial> {
        let node = self
            .backing
            .nodes
            .node_at_ordinal(node, self.control)?
            .ok_or_else(|| self.control.refuse(Stop::SourceStructureIncomplete))?;
        self.provided(self.provider.node_summary(node, self.control))
            .cloned()
    }

    /// Merge `[own, before, after]` as the provider's checked fold does, inside
    /// `region`, whose subtree holds every row the parts summarize.
    fn merge(
        &self,
        region: usize,
        parts: [Option<P::Summary>; 3],
    ) -> Result<Option<P::Summary>, Denial> {
        if parts.iter().all(Option::is_none) {
            return Ok(None);
        }
        let sources = WorthQueryManagedIndexSummarySources::new(&self.context, region);
        self.provided(self.provider.merge_summaries(
            parts.each_ref().map(Option::as_ref),
            &sources,
            self.control,
        ))
        .map(Some)
    }

    fn provided<R>(&self, result: Result<R, ProviderStop<P::Denial>>) -> Result<R, Denial> {
        provider_result(self.execution, self.control, result)
    }
}
