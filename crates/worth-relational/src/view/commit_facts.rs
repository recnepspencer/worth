//! What one commit records about itself: the branch it was made on, the
//! branch clock it took, its parents and its kind.

use worth_id::{BranchId, CommitId};

use super::ReadView;
use crate::git::CommitKind;

/// The selected commit's own facts.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitFacts {
    /// The branch the commit was made on.
    pub branch: BranchId,
    /// The branch clock the commit took: unique per branch, never reused
    /// after an undo.
    pub clock: u64,
    /// The mainline parent first; a merge's source second.
    pub parents: Vec<CommitId>,
    pub kind: CommitKind,
}

impl ReadView {
    /// The facts of the commit this view reads.
    pub fn commit_facts(&self) -> CommitFacts {
        CommitFacts {
            branch: self.selected.branch,
            clock: self.selected.clock,
            parents: self.selected.parents.clone(),
            kind: self.selected.kind,
        }
    }
}
