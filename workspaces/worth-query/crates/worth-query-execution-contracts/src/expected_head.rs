use worth_runtime_world::facade::{CompositeCommitIdentity, ProductBranchIncarnation};

/// Coordinates a caller requires for a fresh publication. This comparison
/// value grants no admission or publication authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryExpectedHead {
    incarnation: ProductBranchIncarnation,
    commit: CompositeCommitIdentity,
    generation: u64,
}

impl WorthQueryExpectedHead {
    pub const fn new(
        incarnation: ProductBranchIncarnation,
        commit: CompositeCommitIdentity,
        generation: u64,
    ) -> Self {
        Self {
            incarnation,
            commit,
            generation,
        }
    }

    pub fn matches(
        &self,
        incarnation: ProductBranchIncarnation,
        commit: &CompositeCommitIdentity,
        generation: u64,
    ) -> bool {
        self.incarnation == incarnation && &self.commit == commit && self.generation == generation
    }
}
