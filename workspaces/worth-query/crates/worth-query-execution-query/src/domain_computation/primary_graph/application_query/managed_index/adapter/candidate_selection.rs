//! Execute a provider probe and seal its candidate selection.
use super::*;
use crate::domain_computation::primary_graph::access_strategy::coverage::RecordedFrontier;
use worth_proof::ManagedCoverageDisposition as Disposition;

impl<S, I, P> TypedIndexProvider<S, I, P>
where
    S: ApplicationSchema + 'static,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    pub(super) fn select_candidates<'frame, 'loan, 'work>(
        &self,
        execution: &ExecutionRequest<'work, 'work>,
        frame: CoverageFrame<'frame, 'loan>,
        control: &'work WorthQueryManagedIndexControl<'work>,
        source: &WorthQueryManagedIndexSourceRows<'work, S, I>,
        probe: &WorthQueryManagedIndexProbeValue<S, I>,
        nodes: &node_backing::ProviderNodeBacking<S, I, P>,
    ) -> Result<CandidateSelection<'frame, 'loan>, WorthQueryManagedIndexWorkDenial> {
        use worth_query_declaration::facade::application_query::ApplicationManagedIndexMembership as Membership;
        let complete = I::MEMBERSHIP != Membership::Candidates;
        if complete {
            provider_result(
                execution,
                control,
                self.provider.validate_probe(probe, control),
            )?;
        }
        let refinement = if frame.posture == worth_query_declaration::facade::application_query::ApplicationManagedIndexMatchPosture::Refined {
                if !complete { return Err(control.refuse(WorthQueryManagedIndexStop::MembershipUnavailable).into()); }
                let callbacks = self.refinement.as_ref().ok_or_else(|| control.refuse(WorthQueryManagedIndexStop::RefinementUnavailable))?;
                provider_result(execution, control, callbacks.validate(&self.provider, probe, control))?;
                Some(callbacks)
            } else { None };
        let mut candidates =
            WorthQueryManagedIndexCandidateWriter::allocate(execution, source, control)?;
        let mut frontier = RecordedFrontier::new();
        if complete {
            let tree = nodes
                .structure
                .as_ref()
                .ok_or_else(|| control.refuse(WorthQueryManagedIndexStop::MembershipUnavailable))?;
            let context = source_structure::SummaryContext::new(tree, source, control);
            crate::domain_computation::primary_graph::access_strategy::coverage::visit(
                tree,
                nodes.nodes.root().map(|id| id.ordinal),
                control,
                &mut |ordinal, slot| {
                    if I::MEMBERSHIP == Membership::CheckedSummarySourceTree {
                        let node =
                            nodes
                                .nodes
                                .node_at_ordinal(ordinal, control)?
                                .ok_or_else(|| {
                                    control.refuse(WorthQueryManagedIndexStop::IncompleteTraversal)
                                })?;
                        let summary = provider_result(
                            execution,
                            control,
                            self.provider.node_summary(node, control),
                        )?;
                        let sources = WorthQueryManagedIndexSummarySources::new(&context, ordinal);
                        if !provider_result(
                            execution,
                            control,
                            self.provider
                                .summary_may_match(summary, &sources, probe, control),
                        )? {
                            frontier.record(execution, ordinal, Disposition::Pruned, control)?;
                            return Ok(false);
                        }
                    }
                    if let Some(slot) = slot {
                        let row = source.get(slot)?;
                        let matches = provider_result(
                            execution,
                            control,
                            self.provider.matches_source(row, probe, control),
                        )?;
                        if matches {
                            candidates.emit(slot)?;
                        }
                        frontier.record(
                            execution,
                            ordinal,
                            if matches {
                                Disposition::Matched
                            } else {
                                Disposition::Excluded
                            },
                            control,
                        )?;
                    } else {
                        frontier.record(execution, ordinal, Disposition::Branch, control)?;
                    }
                    Ok(true)
                },
            )?;
        } else {
            provider_result(
                execution,
                control,
                self.provider
                    .query(source, &nodes.nodes, probe, &mut candidates, control),
            )?;
        }
        source.check()?;
        let (slots, order) = candidates.finish(execution)?;
        if complete {
            let selected = self.coverage.complete(
                execution,
                frame,
                nodes.structure.as_ref().unwrap(),
                frontier,
                I::MEMBERSHIP == Membership::CheckedSummarySourceTree,
                slots,
                control,
            )?;
            let selected = match refinement {
                Some(callbacks) => selected.refine(execution, control, |slot| {
                    provider_result(
                        execution,
                        control,
                        callbacks.evaluate(&self.provider, source.get(slot)?, probe, control),
                    )
                })?,
                None => selected,
            };
            source.check()?;
            Ok(selected)
        } else {
            Ok(CandidateSelection::conservative(frame, slots, order))
        }
    }
}
