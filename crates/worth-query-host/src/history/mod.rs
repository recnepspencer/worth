//! The history tree beneath sessions. Undo and redo move a branch head
//! through its undo groups, preserving undone futures across edits:
//! the first undo from a head opens, in its own delta, a line that keeps
//! that head, so an edit — by this principal or any other, a batch, keyed
//! run, merge or adopted gesture alike — lands on the branch itself and
//! only ends the branch's in-place redo. No principal is ever moved off a
//! branch it shares. Finding futures checks ancestry on one snapshot. Selecting
//! a line switches to its head without replaying its history.
//! A line is forked as a line of its source's own history, so a branch
//! that forbids branching still keeps its history, and its record lands in
//! the fork's own delta. `RecentSteps(n)` keeps the `n` newest lines and
//! deletes older ones with their records, but never a line a session
//! stands on or a gesture is open over; bookmarks are pinned by branches
//! of their own and never truncated. Each gesture has a separate allowance.
//! Closing it discards its memory-only lines with their records.

mod lines;
mod redo;

pub(crate) use redo::choices;
pub use redo::{RedoKind, RedoOffer, RedoWire};

use worth_home::{ForkPlan, ForkProtection, Receipt};
use worth_id::{BranchId, EntityId};
use worth_relational::{BranchHead, DurabilityPolicy, ForkGrantCeiling};

pub(crate) use lines::{bookmark, bookmarks, lines, remove_bookmark, truncated};
pub use lines::{Bookmark, HistoryLine};

use crate::home::{Core, Standing};
use crate::Error;
use worth_home::{ForkNote, LineRetirement};

/// Where one history move left the session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HistoryStep {
    /// A published movement, even when the session could not follow it.
    Moved {
        line: BranchId,
        head: BranchHead,
        selected: bool,
    },
    /// A line selection without a head movement.
    Selected { line: BranchId, head: BranchHead },
    /// More than one future continues from the head. Pass the chosen offer to
    /// [`redo_to(&offer)`](crate::SessionHistory::redo_to) to check both heads.
    ChoiceRequired(Vec<RedoOffer>),
    /// The target lies on a line truncated past the home's retention.
    TruncatedBoundary,
}

/// Bookmark action for [`SessionHistory::bookmark`](crate::SessionHistory::bookmark).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BookmarkOp<'a> {
    /// Pin the session's current head under this name.
    Create(&'a str),
    /// Fork a new history line from the named bookmark and switch to it.
    Goto(&'a str),
    /// Delete the named bookmark and its pinning branch.
    Remove(&'a str),
}

/// A fork `by` makes that keeps its source's own history at `durability`.
pub(crate) fn history_plan(durability: DurabilityPolicy, by: EntityId) -> ForkPlan {
    ForkPlan {
        durability,
        ceiling: ForkGrantCeiling::inherit_all(),
        protection: ForkProtection::HistoryLine,
        by: Some(by),
    }
}

/// Undoes `branch`'s newest undo group for `by`, in one delta with the line
/// that keeps its head when no line keeps it yet.
pub(crate) fn undo(
    core: &Core,
    from: &BranchHead,
    by: worth_relational::Reader,
) -> Result<Receipt, Error> {
    let pending = core.occupied.reserve_fork();
    let (receipt, line) = core.rel.undo_keeping(from, Some(by))?;
    drop(pending);
    if let Some(line) = line {
        drop(retain(core, line, from.branch()));
    }
    Ok(receipt)
}

pub(crate) fn redo(
    core: &Core,
    from: &BranchHead,
    to: &BranchHead,
    by: worth_relational::Reader,
) -> Result<Receipt, Error> {
    Ok(core.rel.redo(from, to, Some(by))?)
}

/// Forks a line from `mark`'s pin for `by` to continue on, recording it in
/// the fork's own delta as a line of the one the bookmark was taken on.
pub(crate) fn fork_line(
    core: &std::sync::Arc<Core>,
    mark: &Bookmark,
    by: EntityId,
) -> Result<Standing, Error> {
    let (source, parent) = (mark.pin(), mark.origin());
    let plan = history_plan(core.rel.branch(source)?.durability(), by);
    let note = ForkNote::HistoryLine {
        parent,
        forked_at: None,
    };
    let pending = core.occupied.reserve_fork();
    let line = core.rel.fork(source, plan, note)?;
    let target = Standing::on(core, line);
    drop(pending);
    drop(retain(core, line, parent));
    Ok(target)
}

/// Best effort after publication. Cleanup cannot undo a landed move.
/// Truncates the oldest lines past `RecentSteps(n)`: never the new line or its parent,
/// one a live session stands on, or one a gesture is open over. Each
/// deletion counts the lines again as it publishes, so passes that overlap
/// never leave fewer than `n`.
fn retain(core: &Core, new: BranchId, parent: BranchId) -> Result<(), Error> {
    let recorded = core.rel.home_records()?.retention_lines(new)?;
    let steps = core.engine_config().delivery_policy().recent_steps;
    if recorded.len() <= steps {
        return Ok(());
    }
    for line in recorded.iter().map(HistoryLine::line) {
        if line == new || line == parent {
            continue;
        }
        // Held until the deletion has landed: no session can step onto the
        // line between this check and its end.
        let Some(_vacant) = core.occupied.retire(line) else {
            continue;
        };
        use worth_relational::Error::{Authz, GestureActive};
        match core.rel.retire_history_line(line, steps) {
            Ok(
                LineRetirement::Retired
                | LineRetirement::AlreadyGone
                | LineRetirement::HasDescendants,
            ) => {}
            Ok(LineRetirement::WithinRetention) => break,
            // A gesture is open over it, or its protection keeps it.
            Err(GestureActive(_) | Authz(_)) => {}
            Err(other) => return Err(other.into()),
        }
    }
    Ok(())
}
