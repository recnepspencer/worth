//! What every commit between two positions of one branch touched.
use super::branch_span::SpanStep;
use super::{CommitTouchFeed, Denial};
use contracts::history::data::coordinates::CommitId;
use contracts::mvcc::publication::application_publication::output_meaning::RequiredOutputPublicationMeaning;
use contracts::transactions::data::primitives::RecordRef;
use std::ops::ControlFlow;
use worth_execution::{ExecutionRequest, MapKernelStop, WorkCeilingDenial};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::RelationalDescriptiveTouch;
use worth_relational_contracts::internal_port as contracts;

/// The half-open span `(after, through]` of one branch's commit chain.
#[derive(Clone, Copy, Debug)]
pub struct CommitTouchRange {
    pub after: CommitId,
    pub through: CommitId,
    /// Commits read before the span counts as no longer retained.
    pub maximum_commits: usize,
}

/// One commit of a span.
#[derive(Clone, Copy, Debug)]
pub struct CommitSpanRead<'a> {
    pub commit: CommitId,
    pub touches: &'a [RelationalDescriptiveTouch],
    pub index_row_touches: Option<&'a [RelationalDescriptiveTouch]>,
    /// The commit published output a producer derived, beside or instead of
    /// what its author wrote.
    pub publishes_derived_output: bool,
    /// Whether the commit retains an authenticated writer partition.
    pub partitions_output_touches: bool,
    /// The route of the output whose producer wrote all of the commit, if one did.
    pub produced: Option<&'a RequiredOutputPublicationMeaning>,
    /// Output records used to classify a scoped read of this commit.
    pub derived_records: &'a [RecordRef],
    /// Per-record producer attribution, including links removed by a producer.
    pub derived_origins: &'a [(RecordRef, &'a RequiredOutputPublicationMeaning)],
    /// Producer creations outside the output roster, still requiring a kind owner.
    pub unclaimed_edit_creations: &'a [RecordRef],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitTouchRangeOutcome {
    /// Every commit of the span was read, newest first.
    Whole,
    /// Part of the mainline span is missing, inexact or beyond the bound. What
    /// was read is not the whole of what the span touched.
    Unretained,
}

impl CommitTouchFeed<'_> {
    /// Read each commit's touches against its first parent, newest first.
    ///
    /// Complexity: O(touches in the span), at most `maximum_commits` commits.
    pub fn read_span(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        range: CommitTouchRange,
        read: &mut dyn FnMut(CommitSpanRead<'_>),
    ) -> Result<CommitTouchRangeOutcome, Denial> {
        if range.after == range.through {
            return Ok(CommitTouchRangeOutcome::Whole);
        }
        let mut result = None;
        let stage = execution.run_native_with_checkpoint(|context| {
            result = Some(self.follow_span(
                execution,
                context,
                (Some(range.after), range.through),
                range.maximum_commits,
                &mut |_, step| {
                    read(step);
                    Ok(ControlFlow::Continue(()))
                },
            ));
        });
        match (stage, result) {
            (Ok(_), Some(result)) => Ok(match result? {
                SpanStep::Exhausted => CommitTouchRangeOutcome::Whole,
                SpanStep::Stopped | SpanStep::Unretained => CommitTouchRangeOutcome::Unretained,
            }),
            (Err(WorkCeilingDenial::Stopped(MapKernelStop::NestedStopped)), Some(Err(cause))) => {
                Err(cause)
            }
            (Err(cause), _) => Err(cause.into()),
            (Ok(_), None) => unreachable!("completed touch span stage"),
        }
    }
}
