//! The history tree beneath sessions. Undo and redo move a branch head
//! through its undo groups, and nothing ever discards an undone future:
//! the first undo from a head forks a line that keeps that head, so an
//! edit — by this principal or any other, a batch, keyed run, merge or
//! adopted gesture alike — lands on the branch itself and only ends the
//! branch's in-place redo. No principal is ever moved off a branch it
//! shares. Every move is O(1): redo steps one group in place, and a
//! checkout, a choice or a bookmark switches lines without walking.
//! A line is forked as a line of its source's own history, so a branch
//! that forbids branching still keeps its history, and its record lands in
//! the fork's own delta. `RecentSteps(n)` keeps the `n` newest lines and
//! deletes older ones with their records, but never a line a session
//! stands on or a gesture is open over; bookmarks are pinned by branches
//! of their own and never truncated.

mod lines;

use worth_home::{ForkPlan, ForkProtection, Receipt, UndoTarget};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{DurabilityPolicy, ForkGrantCeiling};

pub(crate) use lines::{bookmark, bookmarks, lines, remove_bookmark, truncated};
pub use lines::{Bookmark, HistoryLine};

use crate::home::{Core, Standing};
use crate::{Error, Unknown};
use worth_home::{DeleteNote, ForkNote, RecordChange};

/// Where one history move left the session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HistoryStep {
    /// The session's line and head after the move.
    At { line: BranchId, head: CommitId },
    /// More than one future continues from the head; pick one with
    /// [`SessionUndo::redo_to`](crate::SessionUndo::redo_to).
    ChoiceRequired(Vec<BranchId>),
    /// The target lies on a line truncated past the home's retention.
    TruncatedBoundary,
}

/// A fork that keeps `source`'s own history at `durability`.
pub(crate) fn history_plan(durability: DurabilityPolicy) -> ForkPlan {
    ForkPlan {
        durability,
        ceiling: ForkGrantCeiling::inherit_all(),
        protection: ForkProtection::HistoryLine,
        by: None,
    }
}

/// Undoes `branch`'s newest undo group for `by`, first forking a line
/// that keeps its head when no line keeps it yet.
pub(crate) fn undo(core: &Core, branch: BranchId, by: EntityId) -> Result<Receipt, Error> {
    const ATTEMPTS: u8 = 8;
    for _ in 0..ATTEMPTS {
        let pending = core.occupied.reserve_fork();
        let reference = core.rel.branch(branch)?;
        let head = reference.head();
        let landing = core.rel.undo_target(branch)?;
        let mut created = None;
        let line = if reference.redo_tip().is_some() {
            None
        } else if let Some(line) = keeper(core, branch, head, landing)? {
            Some(line)
        } else {
            created = Some(record_line(
                core,
                branch,
                (branch, Some(landing)),
                reference.durability(),
            )?);
            created
        };
        // The writer checks both heads and the landing together. A later
        // publication can never change the fork point of this line.
        let target = UndoTarget::Kept {
            branch,
            head,
            landing,
            line,
        };
        let result = core.rel.undo(target, Some(by));
        drop(pending);
        match result {
            Ok(receipt) => {
                if let Some(line) = line {
                    drop(retain(core, &[line, branch]));
                }
                return Ok(receipt);
            }
            // Recovery may find the undo. Its keeper must survive with it.
            Err(unknown @ worth_relational::Error::OutcomeUnknown(_)) => return Err(unknown.into()),
            Err(refused) => {
                if let Some(line) = created {
                    drop(forget(core, line, false));
                }
                if !matches!(refused, worth_relational::Error::HeadMoved { .. }) {
                    return Err(refused.into());
                }
            }
        }
    }
    Err(Error::Contended { attempts: ATTEMPTS })
}

/// Whether a live line forked from `branch` already holds `head`.
fn keeper(
    core: &Core,
    branch: BranchId,
    head: CommitId,
    landing: CommitId,
) -> Result<Option<BranchId>, Error> {
    for line in lines::lines(core)? {
        if line.parent() == branch
            && line.forked_at() == landing
            && let Some(reference) =
                Unknown::Branch.absent(core.rel.branch(line.line()).map_err(Error::from))?
            && reference.head() == head
        {
            return Ok(Some(line.line()));
        }
    }
    Ok(None)
}

/// Forks a line from `source` under `parent` for a session to continue
/// on, recording it in the fork's own delta.
pub(crate) fn fork_line(
    core: &std::sync::Arc<Core>,
    source: BranchId,
    parent: BranchId,
    durability: DurabilityPolicy,
) -> Result<Standing, Error> {
    let pending = core.occupied.reserve_fork();
    let line = record_line(core, source, (parent, None), durability)?;
    let target = Standing::on(core, line);
    drop(pending);
    drop(retain(core, &[line, parent]));
    Ok(target)
}

/// Forks a line of `source`'s history registered under `parent`, sharing
/// `forked_at` with it (the fork's head when `None`).
fn record_line(
    core: &Core,
    source: BranchId,
    (parent, forked_at): (BranchId, Option<CommitId>),
    durability: DurabilityPolicy,
) -> Result<BranchId, Error> {
    let plan = history_plan(durability);
    Ok(core
        .rel
        .fork(source, plan, ForkNote::HistoryLine { parent, forked_at })?)
}

/// Deletes `line` with its record; `truncating` raises the truncation
/// boundary to it. Answers whether it is gone: a line some branch still
/// references, or whose protection forbids deleting it, stays.
fn forget(core: &Core, line: BranchId, truncating: bool) -> Result<bool, Error> {
    let deleted = core
        .rel
        .delete_branch(line, None, DeleteNote::HistoryLine { truncating })
        .map_err(Error::from);
    use worth_relational::Error::{GestureActive, StillReferencedByBranches};
    match deleted {
        Ok(_) => Ok(true),
        Err(refused) if Unknown::Branch.says(&refused) => {
            core.rel
                .change_records(RecordChange::ForgetMissingLine { line, truncating })?;
            Ok(true)
        }
        Err(Error::Relational(refused))
            if matches!(
                *refused,
                StillReferencedByBranches { .. } | GestureActive(_)
            ) =>
        {
            Ok(false)
        }
        Err(Error::Authz(_)) => Ok(false),
        Err(other) => Err(other),
    }
}

/// Best effort after publication. Cleanup cannot undo a landed move.
/// Truncates the oldest lines past `RecentSteps(n)`: never one in `keep`,
/// one a live session stands on, or one a gesture is open over.
fn retain(core: &Core, keep: &[BranchId]) -> Result<(), Error> {
    let live = lines::lines(core)?;
    let mut excess = live.len().saturating_sub(core.config.recent_steps);
    for line in live {
        if excess == 0 {
            break;
        }
        if keep.contains(&line.line()) || core.occupied.is_occupied(line.line()) {
            continue;
        }
        if forget(core, line.line(), true)? {
            excess -= 1;
        }
    }
    Ok(())
}

/// Every line whose next step continues from `current`'s head and that
/// `visible` admits: `current` itself when it can redo in place, every
/// line at that head that can redo, and every line that forked at that
/// head and moved on — but not a line holding exactly the future
/// `current` redoes to.
pub(crate) fn redo_choices(
    core: &Core,
    current: BranchId,
    visible: &dyn Fn(BranchId) -> Result<bool, Error>,
) -> Result<Vec<BranchId>, Error> {
    let reference = core.rel.branch(current)?;
    let (head, tip) = (reference.head(), reference.redo_tip());
    let mut choices = Vec::new();
    // Each future is offered once, by the oldest visible line leading to it.
    let mut futures: Vec<CommitId> = Vec::new();
    if let Some(tip) = tip
        && visible(current)?
    {
        choices.push(current);
        futures.push(tip);
    }
    let recorded = lines::lines(core)?;
    let own = recorded.iter().find(|line| line.line() == current);
    let mut candidates: Vec<BranchId> = (recorded.iter())
        .flat_map(|line| [line.line(), line.parent()])
        .collect();
    candidates.sort_unstable();
    candidates.dedup();
    for branch in candidates {
        if branch == current {
            continue;
        }
        let Ok(other) = core.rel.branch(branch) else {
            continue;
        };
        let forked_here = (recorded.iter())
            .any(|line| line.line() == branch && line.forked_at() == head)
            || own.is_some_and(|own| own.parent() == branch && own.forked_at() == head);
        let at_head = other.head() == head && other.redo_tip().is_some();
        let moved_on = forked_here && other.head() != head;
        let future = match at_head {
            true => other.redo_tip(),
            false => moved_on.then(|| other.head()),
        };
        if let Some(future) = future.filter(|future| !futures.contains(future))
            && visible(branch)?
        {
            futures.push(future);
            choices.push(branch);
        }
    }
    Ok(choices)
}
