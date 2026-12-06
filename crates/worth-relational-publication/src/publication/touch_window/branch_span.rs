//! Whether the commits between two positions of one branch touched anything a
//! reader depends on. Parent links are followed rather than stream positions,
//! so a fork's commits are judged on the fork's own history.
use super::span_touches::CommitSpanRead;
use super::{
    matching::{select_touches, CommitMatch},
    CommitTouchFeed, CommitTouchInterest, Denial,
};
use contracts::history::data::coordinates::CommitId;
use contracts::transactions::data::primitives::RecordRef;
use std::ops::ControlFlow;
use worth_execution::{ExecutionRequest, MapKernelContext, MapKernelStop, WorkCeilingDenial};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::RelationalDescriptiveTouch;
use worth_relational_contracts::internal_port as contracts;

/// The half-open span `(after, through]` of one branch's commit chain.
#[derive(Clone, Copy)]
pub struct CommitTouchSpan<'a> {
    pub after: CommitId,
    pub through: CommitId,
    /// Commits examined before the span counts as no longer retained.
    pub maximum_commits: usize,
    pub requires_index_row_touches: bool,
    /// Whether one touch moves something the reader depends on.
    pub intersects: &'a dyn Fn(&RelationalDescriptiveTouch) -> bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitTouchSpanVerdict {
    /// Every commit in the span is retained with exact touches and none of
    /// them intersects.
    Untouched,
    Touched,
    /// Part of the first-parent span is missing, inexact or beyond the bound. It
    /// proves nothing, so a caller treats it as touched.
    Unretained,
}

/// How following a span ended.
pub(super) enum SpanStep {
    /// Every commit of the span was visited.
    Exhausted,
    Stopped,
    Unretained,
}

impl CommitTouchFeed<'_> {
    /// Judge one branch span against a reader's dependencies.
    ///
    /// Complexity: O(touches in the span), at most `maximum_commits` commits.
    pub fn span_verdict(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        span: CommitTouchSpan<'_>,
    ) -> Result<CommitTouchSpanVerdict, Denial> {
        let mut index_rows_unretained = false;
        let verdict = self.judge_span(
            execution,
            Some(span.after),
            span.through,
            span.maximum_commits,
            &mut |context, read| {
                if read.touches.iter().any(span.intersects) {
                    return Ok(ControlFlow::Break(()));
                }
                if span.requires_index_row_touches {
                    let Some(touches) = read.index_row_touches else {
                        index_rows_unretained = true;
                        return Ok(ControlFlow::Break(()));
                    };
                    context
                        .checkpoint(touches.len() as u64)
                        .map_err(WorkCeilingDenial::Stopped)?;
                    if touches.iter().any(span.intersects) {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                Ok(ControlFlow::Continue(()))
            },
        )?;
        Ok(if index_rows_unretained {
            CommitTouchSpanVerdict::Unretained
        } else {
            verdict
        })
    }

    /// Prove that an interest is unchanged along the first-parent span. `None`
    /// starts at the empty root. An alternate merge parent does not establish
    /// continuity, even when it was published before `through`.
    pub fn span_interest_verdict(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        after: Option<CommitId>,
        through: CommitId,
        maximum_commits: usize,
        interest: CommitTouchInterest<'_>,
    ) -> Result<CommitTouchSpanVerdict, Denial> {
        self.judge_span(
            execution,
            after,
            through,
            maximum_commits,
            &mut |context, read| {
                Ok(
                    match select_touches(*execution, context, interest, Some(read.touches), true)? {
                        CommitMatch::Irrelevant => ControlFlow::Continue(()),
                        _ => ControlFlow::Break(()),
                    },
                )
            },
        )
    }

    fn judge_span(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        after: Option<CommitId>,
        through: CommitId,
        maximum_commits: usize,
        visit: &mut dyn FnMut(
            &mut MapKernelContext<'_, '_>,
            CommitSpanRead<'_>,
        ) -> Result<ControlFlow<()>, Denial>,
    ) -> Result<CommitTouchSpanVerdict, Denial> {
        if after == Some(through) {
            return Ok(CommitTouchSpanVerdict::Untouched);
        }
        let mut result = None;
        let stage = execution.run_native_with_checkpoint(|context| {
            result = Some(self.follow_span(
                execution,
                context,
                (after, through),
                maximum_commits,
                visit,
            ));
        });
        match (stage, result) {
            (Ok(_), Some(result)) => Ok(match result? {
                SpanStep::Exhausted => CommitTouchSpanVerdict::Untouched,
                SpanStep::Stopped => CommitTouchSpanVerdict::Touched,
                SpanStep::Unretained => CommitTouchSpanVerdict::Unretained,
            }),
            (Err(WorkCeilingDenial::Stopped(MapKernelStop::NestedStopped)), Some(Err(cause))) => {
                Err(cause)
            }
            (Err(cause), _) => Err(cause.into()),
            (Ok(_), None) => unreachable!("completed touch span stage"),
        }
    }

    /// Follow first parents from the newest commit of `(after, through]` until
    /// `visit` stops the walk, the span is exhausted, or part of it is not
    /// retained exactly.
    pub(super) fn follow_span(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        (after, through): (Option<CommitId>, CommitId),
        maximum_commits: usize,
        visit: &mut dyn FnMut(
            &mut MapKernelContext<'_, '_>,
            CommitSpanRead<'_>,
        ) -> Result<ControlFlow<()>, Denial>,
    ) -> Result<SpanStep, Denial> {
        let mut current = through;
        for _ in 0..maximum_commits {
            context.checkpoint(1).map_err(WorkCeilingDenial::Stopped)?;
            let envelope = match self.history.demand_commit_envelope(execution, current) {
                Ok(Some(envelope)) => envelope,
                // History that cannot be read back is history that was not retained.
                Ok(None) | Err(Denial::StorageUnavailable(_)) => return Ok(SpanStep::Unretained),
                Err(cause) => return Err(cause),
            };
            let Some(touches) = envelope.descriptive_touches().exact_touches() else {
                return Ok(SpanStep::Unretained);
            };
            context
                .checkpoint(touches.len() as u64)
                .map_err(WorkCeilingDenial::Stopped)?;
            let derived_origins: Vec<(RecordRef, &_)> =
                match envelope.edit_output_touches() {
                    Some(writes) => writes
                        .map(|(record, origin)| (record.clone(), origin))
                        .collect(),
                    None if envelope.publishes_derived_output() => {
                        envelope
                            .output_origins()
                            .flat_map(|origin| {
                                let members = origin.members.iter().map(move |member| {
                                    (RecordRef::Entity(member.id), &origin.meaning)
                                });
                                members.chain(origin.relations.iter().map(move |edge| {
                                    (RecordRef::Relation(edge.id), &origin.meaning)
                                }))
                            })
                            .collect()
                    }
                    None => Vec::new(),
                };
            let derived: Vec<RecordRef> = derived_origins
                .iter()
                .map(|(record, _)| record.clone())
                .collect();
            let read = CommitSpanRead {
                commit: current,
                touches,
                index_row_touches: envelope.index_row_touches(),
                publishes_derived_output: envelope.publishes_derived_output(),
                partitions_output_touches: envelope.partitions_output_touches(),
                produced: envelope
                    .sole_producer_output()
                    .map(|origin| &origin.meaning),
                derived_records: &derived,
                derived_origins: &derived_origins,
                unclaimed_edit_creations: &envelope
                    .unclaimed_edit_creations()
                    .cloned()
                    .collect::<Vec<_>>(),
            };
            if visit(context, read)?.is_break() {
                return Ok(SpanStep::Stopped);
            }
            // Every envelope describes the change from its first parent.
            // The incoming parent's changes are already in the merge delta.
            let parent = envelope.commit.parents.first().copied();
            if parent == after {
                return Ok(SpanStep::Exhausted);
            }
            let Some(parent) = parent else {
                return Ok(SpanStep::Unretained);
            };
            current = parent;
        }
        Ok(SpanStep::Unretained)
    }
}
