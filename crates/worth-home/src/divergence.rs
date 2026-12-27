//! How two branches diverged: the merge bases of their heads and how many
//! commits each head holds that the other does not, read on one root.

use worth_id::{BranchMergePair, CommitId};

use super::Home;
use crate::Error;

/// How two branches' histories diverged since they last shared a commit.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Divergence {
    /// The maximal common ancestors of the two heads, in id order: one for
    /// a plain fork, more after criss-cross merges.
    pub bases: Vec<CommitId>,
    /// The commits the first branch's head holds that the second's does
    /// not, merged-in ones included.
    pub ahead: usize,
    /// The commits the second branch's head holds that the first's does
    /// not.
    pub behind: usize,
}

impl Home {
    /// How `branch` and `other` diverged, both heads read on one root.
    pub fn divergence(
        &self,
        BranchMergePair {
            target: branch,
            source: other,
        }: BranchMergePair,
    ) -> Result<Divergence, Error> {
        let root = self.root()?;
        let head = root.reference(branch)?.head;
        let other_head = root.reference(other)?.head;
        Ok(Divergence {
            bases: root.graph.merge_bases(head, other_head)?,
            ahead: root.graph.exclusive(head, other_head)?.len(),
            behind: root.graph.exclusive(other_head, head)?.len(),
        })
    }
}
