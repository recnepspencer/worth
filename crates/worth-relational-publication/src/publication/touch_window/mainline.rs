//! Read one retained first-parent suffix in delivery order.
use std::ops::ControlFlow;

use worth_execution::{MapKernelStop, WorkCeilingDenial};

use super::branch_span::SpanStep;
use super::*;

impl CommitTouchFeed<'_> {
    /// Read matching changes in `(after, through]` in publication order. The
    /// selected head may inherit commits authored on another branch. A merge's
    /// delta appears once, against its first parent.
    ///
    /// `None` means the full exact span could not be proven within the bound.
    /// A partial traversal never advances a subscriber checkpoint.
    pub fn touched_mainline_after(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        after: CommitId,
        through: CommitId,
        maximum_commits: usize,
        interest: CommitTouchInterest<'_>,
    ) -> Result<Option<TouchedCommits>, Denial> {
        let mut selected = None;
        let stage = execution.run_native_with_checkpoint(|context| {
            let mut commits = FundedRows::new();
            let result = (|| {
                if after != through {
                    let step = self.follow_span(
                        execution,
                        context,
                        (Some(after), through),
                        maximum_commits,
                        &mut |context, read| {
                            let CommitMatch::Exact(entities) = select_touches(
                                *execution,
                                context,
                                interest,
                                Some(read.touches),
                                false,
                            )?
                            else {
                                return Ok(ControlFlow::Continue(()));
                            };
                            let position = self
                                .position_of(read.commit)
                                .ok_or(Denial::ContentInconsistency)?;
                            commits.push(
                                *execution,
                                context,
                                TouchedCommit {
                                    commit: read.commit,
                                    position,
                                    entities: Some(entities),
                                },
                            )?;
                            Ok(ControlFlow::Continue(()))
                        },
                    )?;
                    if !matches!(step, SpanStep::Exhausted) {
                        return Ok(None);
                    }
                }
                context
                    .checkpoint(commits.rows.len() as u64)
                    .map_err(WorkCeilingDenial::Stopped)?;
                commits.rows.reverse();
                let next_cursor = Some(
                    self.position_of(through)
                        .ok_or(Denial::ContentInconsistency)?,
                );
                Ok(Some(TouchedCommits {
                    commits,
                    next_cursor,
                    work_remaining: false,
                    caught_up_to_latest: true,
                }))
            })();
            selected = Some(result);
        });
        match (stage, selected) {
            (Ok(_), Some(result)) => result,
            (Err(WorkCeilingDenial::Stopped(MapKernelStop::NestedStopped)), Some(Err(cause))) => {
                Err(cause)
            }
            (Err(cause), _) => Err(cause.into()),
            (Ok(_), None) => unreachable!("completed mainline touch selection"),
        }
    }
}
