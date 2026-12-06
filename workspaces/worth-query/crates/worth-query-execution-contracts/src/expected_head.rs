use worth_foundational::{
    facade::{DurableProductBranchReference, DurableWorldOwnerIdentity},
    Sha256Digest,
};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_runtime_world::facade::{CompositeCommitIdentity, ProductBranchIncarnation};

mod wire;
pub use wire::ExpectedHeadDecodeError;

/// The exact branch head required for a fresh keyed write. A Directory token
/// survives reopen. A Memory token is scoped to its live Home.
/// This comparison value grants no admission or publication authority.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WorthQueryExpectedHead(HeadScope);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum HeadScope {
    Directory(CanonicalDigestId),
    Live {
        branch: ProductBranchIncarnation,
        commit: CompositeCommitIdentity,
        generation: u64,
    },
}

impl WorthQueryExpectedHead {
    #[doc(hidden)]
    pub fn new(
        branch: ProductBranchIncarnation,
        commit: CompositeCommitIdentity,
        generation: u64,
    ) -> Self {
        let owner = branch.owner_identity();
        if owner == commit.owner_identity()
            && let Some(durable) = owner.durable()
        {
            return Self::directory(durable, branch.ordinal(), commit.ordinal(), generation);
        }
        Self(HeadScope::Live {
            branch,
            commit,
            generation,
        })
    }

    #[doc(hidden)]
    pub fn from_recorded(reference: &DurableProductBranchReference) -> Self {
        let branch = reference.incarnation();
        Self::directory(
            branch.owner(),
            branch.ordinal(),
            reference.selected_commit().ordinal(),
            reference.generation().get(),
        )
    }

    /// Constant-cost comparison against an owner-observed branch head.
    #[doc(hidden)]
    pub fn matches(
        &self,
        branch: ProductBranchIncarnation,
        commit: &CompositeCommitIdentity,
        generation: u64,
    ) -> bool {
        *self == Self::new(branch, *commit, generation)
    }

    fn directory(
        owner: DurableWorldOwnerIdentity,
        branch_ordinal: u64,
        commit_ordinal: u64,
        generation: u64,
    ) -> Self {
        let mut digest = Sha256Digest::default();
        digest.update(b"worth.query.expected-head.v1");
        digest.update(&owner.home().bytes());
        digest.update(&owner.slot().get().to_le_bytes());
        digest.update(&branch_ordinal.to_le_bytes());
        digest.update(&commit_ordinal.to_le_bytes());
        digest.update(&generation.to_le_bytes());
        Self(HeadScope::Directory(CanonicalDigestId::new(
            digest.finish(),
        )))
    }
}
