//! How far back a branch can undo: the commits its head or undone tip still
//! needs on its own first-parent line.
use super::super::support::effective_parent;
use super::super::{lock_index, CompositeHistoryCatalogState};
use super::installed;
use crate::identity::CompositeCommitIdentity;

/// The most commits below a live head, or below an undone tip, that an
/// installed World keeps for personal undo and redo.
const UNDO_WINDOW: usize = 128;

/// Bound the undo windows of all admitted branches to half of each installed
/// resource they consume. Each retained commit can hold two exact component
/// pins and carry an observation during recovery. The other half remains
/// available to heads, publication, and other retention obligations.
pub(in crate::history::catalog) const fn installed_undo_window(
    budgets: &crate::budget::RuntimeWorldBudgets,
) -> usize {
    let branches = match budgets.live_product_branches().get() {
        Some(branches) => branches,
        None => 1,
    };
    let mut window = UNDO_WINDOW;
    if let Some(commits) = budgets.retained_composite_commits().get() {
        let per_branch = commits / 2 / branches;
        if per_branch < window {
            window = per_branch;
        }
    }
    if let Some(observations) = budgets.active_observations().get() {
        let per_branch = observations / 2 / branches;
        if per_branch < window {
            window = per_branch;
        }
    }
    if let Some(pins) = budgets.unique_exact_component_pins().get() {
        let per_branch = pins / 4 / branches;
        if per_branch < window {
            window = per_branch;
        }
    }
    window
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
    preserve_live_head: bool,
) -> bool {
    let window = state.limits.undo_window();
    let mut index = lock_index(&state.reachability);
    let mut current = child.clone();
    for _ in 0..window {
        let Some(record) = index.lookup(&current) else {
            return false;
        };
        if record.held_by_product_head() && preserve_live_head {
            return true;
        }
        if record.descendant_dependencies() == 0 {
            return !record.held_by_product_head();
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
