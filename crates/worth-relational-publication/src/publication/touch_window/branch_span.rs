//! Whether the commits between two positions of one branch touched anything a
//! reader depends on. Parent links are followed rather than stream positions,
//! so a fork's commits are judged on the fork's own history.
use super::span_touches::CommitSpanRead;
use super::{CommitTouchFeed, Denial};
use contracts::history::data::coordinates::CommitId;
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
    /// Whether one touch moves something the reader depends on.
    pub intersects: &'a dyn Fn(&RelationalDescriptiveTouch) -> bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitTouchSpanVerdict {
    /// Every commit in the span is retained with exact touches and none of
    /// them intersects.
    Untouched,
    Touched,
    /// Part of the span is missing, inexact, merged or beyond the bound. It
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
        if span.after == span.through {
            return Ok(CommitTouchSpanVerdict::Untouched);
        }
        let mut result = None;
        let stage = execution.run_native_with_checkpoint(|context| {
            result = Some(self.walk_span(execution, context, span));
        });
        match (stage, result) {
            (Ok(_), Some(result)) => result,
            (Err(WorkCeilingDenial::Stopped(MapKernelStop::NestedStopped)), Some(Err(cause))) => {
                Err(cause)
            }
            (Err(cause), _) => Err(cause.into()),
            (Ok(_), None) => unreachable!("completed touch span stage"),
        }
    }

    fn walk_span(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        span: CommitTouchSpan<'_>,
    ) -> Result<CommitTouchSpanVerdict, Denial> {
        let step = self.follow_span(
            execution,
            context,
            (span.after, span.through),
            span.maximum_commits,
            false,
            &mut |read| match read.touches.iter().any(span.intersects) {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            },
        )?;
        Ok(match step {
            SpanStep::Exhausted => CommitTouchSpanVerdict::Untouched,
            SpanStep::Stopped => CommitTouchSpanVerdict::Touched,
            SpanStep::Unretained => CommitTouchSpanVerdict::Unretained,
        })
    }

    /// Follow parent links from the newest commit of `(after, through]` until
    /// `visit` stops the walk, the span is exhausted, or part of it is not
    /// retained exactly.
    pub(super) fn follow_span(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut MapKernelContext<'_, '_>,
        (after, through): (CommitId, CommitId),
        maximum_commits: usize,
        cross_merge_mainlines: bool,
        visit: &mut dyn FnMut(CommitSpanRead<'_>) -> ControlFlow<()>,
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
            let read = CommitSpanRead {
                commit: current,
                touches,
                publishes_derived_output: envelope.publishes_derived_output(),
            };
            if visit(read).is_break() {
                return Ok(SpanStep::Stopped);
            }
            let parents = envelope.commit.parents.as_slice();
            let parent = match parents {
                [parent] => parent,
                [mainline, _] if cross_merge_mainlines => mainline,
                _ => return Ok(SpanStep::Unretained),
            };
            if *parent == after {
                return Ok(SpanStep::Exhausted);
            }
            current = *parent;
        }
        Ok(SpanStep::Unretained)
    }
}
