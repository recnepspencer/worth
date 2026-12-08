//! What made each settled commit, and where each merge into a branch stands.
//!
//! A merge's effects are carried by one commit at a time: the merge itself, the
//! revert of its undo, or its reapplication. Reverting that carrier undoes the
//! merge; reverting the undo, or reapplying it, makes a new carrier. So however
//! long the chain of reverts, the state follows what the branch holds.
use super::vocabulary::{HomeCommitProvenance, HomeCommitProvenanceKind as Kind};
use std::collections::{BTreeMap, HashMap};

mod checkpoint;

/// Where one merge into a branch stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HomeMergeOccurrence {
    Active,
    /// A revert of the commit carrying the merge stands on the branch.
    Undone {
        undo_commit: u64,
    },
    /// The undo was applied again under new identities, by this commit.
    Reapplied {
        reapply_commit: u64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Standing {
    Live { carrier: u64, reapplied: bool },
    Undone { undo_commit: u64 },
}

#[derive(Default)]
pub(super) struct MergeOccurrences {
    provenance: BTreeMap<(u64, u64), HomeCommitProvenance>,
    standing: BTreeMap<(u64, u64), Standing>,
    /// The commit that carries a live merge's effects, and the merge.
    carriers: HashMap<(u64, u64), u64>,
    /// The revert that undid a merge, and the merge.
    undoing: HashMap<(u64, u64), u64>,
    /// Each undone merge of a branch, by merge commit, and its undo.
    undone: BTreeMap<(u64, u64), u64>,
    /// How far each branch's history has been read for what made its commits.
    reconciled: BTreeMap<u64, u64>,
}

impl MergeOccurrences {
    pub(super) fn provenance(&self, branch: u64, commit: u64) -> Option<HomeCommitProvenance> {
        self.provenance.get(&(branch, commit)).copied()
    }

    /// Whether `made` is already recorded: exactly, or more precisely. History
    /// reads a promotion as a merge and a reapplication as a revert; a record
    /// that named it so already holds what history reads.
    pub(super) fn holds(&self, made: &HomeCommitProvenance) -> bool {
        self.provenance
            .get(&(made.branch, made.commit))
            .is_some_and(|held| {
                held == made || refines(held.kind, made.kind) && same_commit(held, made)
            })
    }

    /// Whether `made` contradicts what is recorded of its commit.
    pub(super) fn contradicts(&self, made: &HomeCommitProvenance) -> bool {
        self.provenance
            .get(&(made.branch, made.commit))
            .is_some_and(|held| !same_commit(held, made))
    }

    pub(super) fn reconciled_through(&self, branch: u64) -> u64 {
        self.reconciled.get(&branch).copied().unwrap_or(0)
    }

    pub(super) fn reconcile(&mut self, branch: u64, revision: u64) {
        let through = self.reconciled.entry(branch).or_insert(0);
        *through = (*through).max(revision);
    }

    pub(super) fn occurrence(&self, branch: u64, merge: u64) -> Option<HomeMergeOccurrence> {
        Some(match self.standing.get(&(branch, merge))? {
            Standing::Live {
                carrier,
                reapplied: true,
            } => HomeMergeOccurrence::Reapplied {
                reapply_commit: *carrier,
            },
            Standing::Live { .. } => HomeMergeOccurrence::Active,
            Standing::Undone { undo_commit } => HomeMergeOccurrence::Undone {
                undo_commit: *undo_commit,
            },
        })
    }

    /// Every merge of `branch` that stands undone: its provenance and its undo.
    pub(super) fn undone_merges(&self, branch: u64) -> Vec<(HomeCommitProvenance, u64)> {
        (self.undone.range((branch, 0)..=(branch, u64::MAX)))
            .filter_map(|(key, undo_commit)| Some((*self.provenance.get(key)?, *undo_commit)))
            .collect()
    }

    /// Fold one commit's provenance. The caller has refused a contradiction.
    pub(super) fn note(&mut self, made: HomeCommitProvenance) {
        let (branch, commit) = (made.branch, made.commit);
        if let Some(held) = self.provenance.get_mut(&(branch, commit)) {
            // History named the commit first, less precisely: a promotion's or a
            // reapplication's own record names it exactly.
            if !refines(made.kind, held.kind) {
                return;
            }
            held.kind = made.kind;
            if made.kind == Kind::Reapply
                && let Some(&merge) = self.carriers.get(&(branch, commit))
            {
                let live = Standing::Live {
                    carrier: commit,
                    reapplied: true,
                };
                self.standing.insert((branch, merge), live);
            }
            return;
        }
        let origin = (branch, made.origin);
        match made.kind {
            Kind::Merge | Kind::Promote => {
                let live = Standing::Live {
                    carrier: commit,
                    reapplied: false,
                };
                self.standing.insert((branch, commit), live);
                self.carriers.insert((branch, commit), commit);
            }
            Kind::Revert => {
                if let Some(merge) = self.carriers.remove(&origin) {
                    self.mark_undone(branch, merge, commit);
                } else if let Some(merge) = self.undoing.remove(&origin) {
                    self.restore(branch, merge, commit, false);
                }
            }
            Kind::Reapply => {
                if let Some(merge) = self.undoing.remove(&origin) {
                    self.restore(branch, merge, commit, true);
                }
            }
            Kind::CherryPick => {}
        }
        self.provenance.insert((branch, commit), made);
    }

    fn mark_undone(&mut self, branch: u64, merge: u64, undo_commit: u64) {
        self.standing
            .insert((branch, merge), Standing::Undone { undo_commit });
        self.undoing.insert((branch, undo_commit), merge);
        self.undone.insert((branch, merge), undo_commit);
    }

    fn restore(&mut self, branch: u64, merge: u64, carrier: u64, reapplied: bool) {
        let live = Standing::Live { carrier, reapplied };
        self.standing.insert((branch, merge), live);
        self.carriers.insert((branch, carrier), merge);
        self.undone.remove(&(branch, merge));
    }
}

/// Whether `precise` names a commit more precisely than history's `read`.
fn refines(precise: Kind, read: Kind) -> bool {
    matches!(
        (precise, read),
        (Kind::Promote, Kind::Merge) | (Kind::Reapply, Kind::Revert)
    )
}

/// One commit's provenance, as two records can name it: a promotion's record
/// and history's merge are the same commit, from the same head.
fn same_commit(held: &HomeCommitProvenance, made: &HomeCommitProvenance) -> bool {
    let merged = |kind| matches!(kind, Kind::Merge | Kind::Promote);
    let restored = |kind| matches!(kind, Kind::Revert | Kind::Reapply);
    held.revision == made.revision
        && held.origin == made.origin
        && (held.kind == made.kind
            || (merged(held.kind) && merged(made.kind))
            || (restored(held.kind) && restored(made.kind)))
}
