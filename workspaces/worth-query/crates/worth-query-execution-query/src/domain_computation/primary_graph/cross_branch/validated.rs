//! Commits judged at Relational's commit boundary, kept for the head moves
//! that publish them.
//!
//! A commit's mapped entities stay until that commit publishes: a durable
//! publication retried after a withdrawn offer, or another commit validated on
//! the same branch meanwhile, still finds its own mapping.
use std::collections::HashMap;
use worth_relational::facade::history::{BranchId, CommitId};

/// Validated commits kept per branch; older ones never published.
const PER_BRANCH: usize = 16;

pub(crate) struct ValidatedCommits<M> {
    by_branch: HashMap<BranchId, Vec<(CommitId, M)>>,
}

impl<M> Default for ValidatedCommits<M> {
    fn default() -> Self {
        Self {
            by_branch: HashMap::new(),
        }
    }
}

impl<M: Clone> ValidatedCommits<M> {
    pub(crate) fn keep(&mut self, branch: &BranchId, commit: CommitId, mapped: M) {
        let kept = self.by_branch.entry(branch.clone()).or_default();
        kept.retain(|(validated, _)| *validated != commit);
        if kept.len() == PER_BRANCH {
            kept.remove(0);
        }
        kept.push((commit, mapped));
    }

    /// The mapping validated for `commit`, kept until it publishes.
    pub(crate) fn find(&self, branch: &BranchId, commit: CommitId) -> Option<M> {
        self.by_branch
            .get(branch)?
            .iter()
            .find(|(validated, _)| *validated == commit)
            .map(|(_, mapped)| mapped.clone())
    }

    pub(crate) fn published(&mut self, branch: &BranchId, commit: CommitId) {
        if let Some(kept) = self.by_branch.get_mut(branch) {
            kept.retain(|(validated, _)| *validated != commit);
            if kept.is_empty() {
                self.by_branch.remove(branch);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branch() -> BranchId {
        BranchId("main".to_owned())
    }

    #[test]
    fn a_retried_publication_finds_its_mapping_until_it_publishes() {
        let mut validated = ValidatedCommits::default();
        validated.keep(&branch(), CommitId(1), "one");
        assert_eq!(validated.find(&branch(), CommitId(1)), Some("one"));
        assert_eq!(
            validated.find(&branch(), CommitId(1)),
            Some("one"),
            "a withdrawn offer's retry is judged with the same mapping"
        );
        validated.published(&branch(), CommitId(1));
        assert_eq!(validated.find(&branch(), CommitId(1)), None);
    }

    #[test]
    fn commits_validated_together_on_one_branch_keep_their_own_mappings() {
        let mut validated = ValidatedCommits::default();
        validated.keep(&branch(), CommitId(1), "one");
        validated.keep(&branch(), CommitId(2), "two");
        assert_eq!(validated.find(&branch(), CommitId(1)), Some("one"));
        validated.published(&branch(), CommitId(2));
        assert_eq!(validated.find(&branch(), CommitId(1)), Some("one"));
    }

    #[test]
    fn a_branch_keeps_a_bounded_number_of_unpublished_commits() {
        let mut validated = ValidatedCommits::default();
        for commit in 0..=PER_BRANCH as u64 {
            validated.keep(&branch(), CommitId(commit), commit);
        }
        assert_eq!(validated.find(&branch(), CommitId(0)), None);
        assert_eq!(
            validated.find(&branch(), CommitId(PER_BRANCH as u64)),
            Some(PER_BRANCH as u64)
        );
    }
}
