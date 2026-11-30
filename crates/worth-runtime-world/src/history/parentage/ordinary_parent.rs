use crate::identity::CompositeCommitIdentity;

/// The one parent of a commit that merges nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrdinaryParent {
    commit: CompositeCommitIdentity,
}

impl OrdinaryParent {
    pub(crate) fn new(commit: CompositeCommitIdentity) -> Self {
        Self { commit }
    }

    pub fn commit(&self) -> &CompositeCommitIdentity {
        &self.commit
    }
}
