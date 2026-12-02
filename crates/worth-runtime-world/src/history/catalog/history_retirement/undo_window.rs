//! How far back a branch can undo: the commits its head or undone tip still
//! needs on its own first-parent line.
use super::super::support::effective_parent;
use super::super::{lock_index, CompositeHistoryCatalogState};
use super::installed;
use crate::identity::CompositeCommitIdentity;

/// The most commits below a live head, or below an undone tip, that an
/// installed World keeps for personal undo and redo.
const UNDO_WINDOW: usize = 128;

/// The undo window of a history holding at most `maximum_commits`: a quarter
/// of them, so the windows of a few heads never crowd out what else history
/// holds, and at most [`UNDO_WINDOW`]. A workspace undoes at most this many
/// steps. The catalog's own unit tests keep none unless they ask, so they
/// observe retirement right behind a head.
pub(in crate::history::catalog) const fn installed_undo_window(
    maximum_commits: crate::budget::RuntimeWorldBudgetLimit,
) -> usize {
    if cfg!(test) {
        return 0;
    }
    match maximum_commits.get() {
        Some(commits) if commits / 4 < UNDO_WINDOW => commits / 4,
        _ => UNDO_WINDOW,
    }
}

/// Whether a retirement candidate whose sole child is `child` is at most the
/// contract's undo window of first-parent steps below a live head or a tip: a commit no
/// other commit continues, which is a head or a step an undo left behind.
///
/// A fork point ends the walk: it is kept itself, and what is above it is
/// counted from its own lines.
///
/// Complexity: O(undo window) reachability lookups, independent of the
/// history behind the candidate.
pub(super) fn within(
    state: &CompositeHistoryCatalogState,
    child: &CompositeCommitIdentity,
) -> bool {
    let window = state.limits.undo_window();
    let mut index = lock_index(&state.reachability);
    let mut current = child.clone();
    for _ in 0..window {
        let Some(record) = index.lookup(&current) else {
            return false;
        };
        if record.held_by_product_head() || record.descendant_dependencies() == 0 {
            return true;
        }
        match record.sole_installed_child() {
            Some(next) => current = next.clone(),
            None => return false,
        }
    }
    false
}

/// The commit that left the undo window when `commit` stopped being the
/// head: the one exactly the window's length below it on its first-parent
/// line. It was kept while inside the window, so retirement assesses it
/// again now.
///
/// Complexity: O(undo window) parent reads.
pub(super) fn leaving(
    state: &CompositeHistoryCatalogState,
    commit: &CompositeCommitIdentity,
) -> Option<CompositeCommitIdentity> {
    let window = state.limits.undo_window();
    if window == 0 {
        return None;
    }
    let mut current = commit.clone();
    for _ in 0..window {
        let entry = installed(state, &current)?;
        let (parent, _) = effective_parent(state, entry.commit())?;
        current = parent;
    }
    installed(state, &current).map(|_| current)
}
