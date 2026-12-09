//! The history tree beneath sessions. Undo and redo move a branch head
//! through its undo groups; an edit made after undo never discards the
//! undone future: the edit continues on a new line forked at the head, and
//! the old line keeps its redo. Lines and bookmarks are home records;
//! `RecentSteps(n)` keeps the `n` newest lines and truncates older ones.

mod lines;

use worth_id::{BranchId, CommitId};

pub use lines::HistoryLine;
pub(crate) use lines::{bookmark, line_of, lines, put_bookmark};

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

/// Before an edit on `branch`: when its head has an undone future, forks
/// the new line the edit continues on and answers it.
pub(crate) fn diverge(core: &Core, branch: BranchId) -> Result<Option<BranchId>, Error> {
    let reference = core.rel.branch(branch)?;
    if reference.redo_tip().is_none() {
        return Ok(None);
    }
    let _records = core.records.lock()?;
    let line = core.rel.fork(branch, reference.durability())?;
    let ordinal = lines::lines(core)?.len() as u64 + 1;
    let record = HistoryLine {
        line,
        parent: branch,
        forked_at: reference.head(),
        ordinal,
        truncated: false,
    };
    lines::put_line(core, &record, true)?;
    retain(core, &[line, branch])?;
    Ok(Some(line))
}

/// Truncates the oldest lines past `RecentSteps(n)`, never one in `keep`.
fn retain(core: &Core, keep: &[BranchId]) -> Result<(), Error> {
    let live: Vec<HistoryLine> = lines::lines(core)?
        .into_iter()
        .filter(|line| !line.truncated)
        .collect();
    let excess = live.len().saturating_sub(core.config.recent_steps);
    for mut line in live
        .into_iter()
        .filter(|line| !keep.contains(&line.line))
        .take(excess)
    {
        match core.rel.delete_branch(line.line) {
            Ok(_) | Err(worth_relational::Error::UnknownBranch(_)) => {}
            Err(worth_relational::Error::StillReferencedByBranches { .. }) => continue,
            Err(other) => return Err(other.into()),
        }
        line.truncated = true;
        lines::put_line(core, &line, false)?;
    }
    Ok(())
}

/// Every line whose next step continues from `current`'s head.
pub(crate) fn redo_choices(core: &Core, current: BranchId) -> Result<Vec<BranchId>, Error> {
    let reference = core.rel.branch(current)?;
    let head = reference.head();
    let mut choices = Vec::new();
    if reference.redo_tip().is_some() {
        choices.push(current);
    }
    let recorded = lines::lines(core)?;
    let live = |branch: BranchId| {
        !recorded
            .iter()
            .any(|line| line.line == branch && line.truncated)
    };
    // Every line and every line a recorded one forked from: the root line
    // is never recorded itself.
    let mut candidates: Vec<BranchId> = recorded
        .iter()
        .flat_map(|line| [line.line, line.parent])
        .collect();
    candidates.sort_unstable();
    candidates.dedup();
    for branch in candidates
        .into_iter()
        .filter(|branch| *branch != current && live(*branch))
    {
        let Ok(other) = core.rel.branch(branch) else {
            continue;
        };
        let forked_here = recorded
            .iter()
            .any(|line| line.line == branch && line.parent == current && line.forked_at == head);
        let continues = (other.head() == head && other.redo_tip().is_some())
            || (forked_here && other.head() != head);
        if continues {
            choices.push(branch);
        }
    }
    Ok(choices)
}

/// Moves `line`'s head to `commit` along its undo and redo steps; `false`
/// when `commit` is on neither.
pub(crate) fn walk_to(core: &Core, line: BranchId, commit: CommitId) -> Result<bool, Error> {
    for step in [worth_relational::Home::undo, worth_relational::Home::redo] {
        while core.rel.branch(line)?.head() != commit {
            match step(&core.rel, line) {
                Ok(_) => {}
                Err(
                    worth_relational::Error::NothingToUndo | worth_relational::Error::NothingToRedo,
                ) => break,
                Err(other) => return Err(other.into()),
            }
        }
    }
    Ok(core.rel.branch(line)?.head() == commit)
}
