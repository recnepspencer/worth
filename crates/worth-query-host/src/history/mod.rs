//! The history tree beneath sessions. Undo and redo move a branch head
//! through its undo groups, and nothing ever discards an undone future:
//! the first undo from a head forks a line that keeps that head, so an
//! edit — by this principal or any other, a batch, keyed run, merge or
//! adopted gesture alike — lands on the branch itself and only ends the
//! branch's in-place redo. No principal is ever moved off a branch it
//! shares. Every move is O(1): redo steps one group in place, and a
//! checkout, a choice or a bookmark switches lines without walking.
//! `RecentSteps(n)` keeps the `n` newest lines and truncates older ones,
//! but never a line a session stands on or a gesture is open over;
//! bookmarks are pinned by branches of their own and never truncated.

mod lines;

use worth_id::{BranchId, CommitId};
use worth_relational::{DurabilityPolicy, ForkGrantCeiling, Receipt};

pub(crate) use lines::{bookmark, bookmarks, line_of, lines, put_bookmark};
pub use lines::{Bookmark, HistoryLine};

use crate::home::Core;
use crate::Error;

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

/// Undoes `branch`'s newest undo group, first forking a line that keeps
/// its head when no line keeps it yet.
pub(crate) fn undo(core: &Core, branch: BranchId) -> Result<Receipt, Error> {
    let _records = core.records.lock()?;
    let reference = core.rel.branch(branch)?;
    let head = reference.head();
    let kept = reference.redo_tip().is_some() || keeps(core, branch, head)?;
    let keeper = match kept {
        true => None,
        false => Some(core.rel.fork(branch, reference.durability())?),
    };
    let receipt = match core.rel.undo(branch) {
        Ok(receipt) => receipt,
        Err(refused) => {
            if let Some(keeper) = keeper {
                core.rel.delete_branch(keeper)?;
            }
            return Err(refused.into());
        }
    };
    if let Some(keeper) = keeper {
        let forked_at = core.rel.branch(branch)?.head();
        record_line(core, keeper, branch, forked_at)?;
    }
    Ok(receipt)
}

/// Whether a live line forked from `branch` already holds `head`.
fn keeps(core: &Core, branch: BranchId, head: CommitId) -> Result<bool, Error> {
    for line in lines::lines(core)? {
        if line.parent == branch && !line.truncated && core.rel.branch(line.line)?.head() == head {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Forks a line from `source` (whose head is `forked_at`) under `parent`,
/// for a session to continue on.
pub(crate) fn fork_line(
    core: &Core,
    source: BranchId,
    parent: BranchId,
    durability: DurabilityPolicy,
) -> Result<BranchId, Error> {
    let _records = core.records.lock()?;
    let forked_at = core.rel.branch(source)?.head();
    let line = core
        .rel
        .fork_under(source, durability, ForkGrantCeiling::inherit_all())?;
    record_line(core, line, parent, forked_at)?;
    Ok(line)
}

fn record_line(
    core: &Core,
    line: BranchId,
    parent: BranchId,
    forked_at: CommitId,
) -> Result<(), Error> {
    let ordinal = lines::lines(core)?.len() as u64 + 1;
    let record = HistoryLine {
        line,
        parent,
        forked_at,
        ordinal,
        truncated: false,
    };
    lines::put_line(core, &record)?;
    retain(core, &[line, parent])
}

/// Truncates the oldest lines past `RecentSteps(n)`: never one in `keep`,
/// one a live session stands on, or one a gesture is open over.
fn retain(core: &Core, keep: &[BranchId]) -> Result<(), Error> {
    let live: Vec<HistoryLine> = lines::lines(core)?
        .into_iter()
        .filter(|line| !line.truncated)
        .collect();
    let mut excess = live.len().saturating_sub(core.config.recent_steps);
    for mut line in live {
        if excess == 0 {
            break;
        }
        if keep.contains(&line.line) || core.is_occupied(line.line)? {
            continue;
        }
        match core.rel.branch(line.line) {
            Ok(reference) if reference.gesture().is_some() => continue,
            Ok(_) => match core.rel.delete_branch(line.line) {
                Ok(_) => {}
                Err(worth_relational::Error::StillReferencedByBranches { .. }) => continue,
                Err(other) => return Err(other.into()),
            },
            Err(worth_relational::Error::UnknownBranch(_)) => {}
            Err(other) => return Err(other.into()),
        }
        line.truncated = true;
        lines::put_line(core, &line)?;
        excess -= 1;
    }
    Ok(())
}

/// Every line whose next step continues from `current`'s head: `current`
/// itself when it can redo in place, every line at that head that can
/// redo, and every line that forked at that head and moved on — but not a
/// line holding exactly the future `current` redoes to.
pub(crate) fn redo_choices(core: &Core, current: BranchId) -> Result<Vec<BranchId>, Error> {
    let reference = core.rel.branch(current)?;
    let (head, tip) = (reference.head(), reference.redo_tip());
    let mut choices = Vec::new();
    // Each future is offered once, by the oldest line that leads to it.
    let mut futures: Vec<CommitId> = Vec::new();
    if let Some(tip) = tip {
        choices.push(current);
        futures.push(tip);
    }
    let recorded = lines::lines(core)?;
    let truncated = |branch: BranchId| {
        recorded
            .iter()
            .any(|line| line.line == branch && line.truncated)
    };
    let own = recorded.iter().find(|line| line.line == current);
    let mut candidates: Vec<BranchId> = recorded
        .iter()
        .flat_map(|line| [line.line, line.parent])
        .collect();
    candidates.sort_unstable();
    candidates.dedup();
    for branch in candidates {
        if branch == current || truncated(branch) {
            continue;
        }
        let Ok(other) = core.rel.branch(branch) else {
            continue;
        };
        let forked_here = recorded
            .iter()
            .any(|line| line.line == branch && line.forked_at == head)
            || own.is_some_and(|own| own.parent == branch && own.forked_at == head);
        let at_head = other.head() == head && other.redo_tip().is_some();
        let moved_on = forked_here && other.head() != head;
        let future = match at_head {
            true => other.redo_tip(),
            false => moved_on.then(|| other.head()),
        };
        if let Some(future) = future.filter(|future| !futures.contains(future)) {
            futures.push(future);
            choices.push(branch);
        }
    }
    Ok(choices)
}
