use std::sync::Arc;

use crate::history::CompositeRuntimeWorldCommit;
use crate::identity::{
    CompositeCommitIdentity, ProductBranchIdentity, ProductBranchIncarnation,
    ProductBranchReferenceGeneration, RuntimeWorldOwnerIdentity,
};

/// One owner-issued immutable product-reference image. Its commit supplies
/// both selected identity and basis, preventing mixed observations. The value
/// is evidence captured at one linearization point, not continuing authority
/// or a promise that the referenced head remains current.
#[derive(Debug, Clone)]
pub struct ProductBranchReferenceSnapshot {
    owner: RuntimeWorldOwnerIdentity,
    branch: ProductBranchIdentity,
    lifecycle: ProductBranchIncarnation,
    generation: ProductBranchReferenceGeneration,
    commit: Option<Arc<CompositeRuntimeWorldCommit>>,
}

impl PartialEq for ProductBranchReferenceSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.owner == other.owner
            && self.branch == other.branch
            && self.lifecycle == other.lifecycle
            && self.generation == other.generation
            && self.commit_owner().identity() == other.commit_owner().identity()
            && crate::basis::compare_exact(
                self.commit_owner().basis(),
                other.commit_owner().basis(),
            )
            .is_ok()
    }
}

impl Eq for ProductBranchReferenceSnapshot {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProductBranchReferenceSnapshotDenial {
    BranchOwnerMismatch,
    LifecycleOwnerMismatch,
    CommitOwnerMismatch,
    BasisOwnerMismatch,
}

impl ProductBranchReferenceSnapshot {
    fn commit_owner(&self) -> &Arc<CompositeRuntimeWorldCommit> {
        self.commit
            .as_ref()
            .expect("only serving snapshot exposes original commit")
    }
    pub(crate) fn begin_home_retirement(&mut self) -> crate::history::CompositeCommitRetirement {
        crate::history::CompositeCommitRetirement::new(
            self.commit.take().expect("original snapshot consumed once"),
        )
    }

    pub(crate) fn owner_issued(
        owner: RuntimeWorldOwnerIdentity,
        branch: ProductBranchIdentity,
        lifecycle: ProductBranchIncarnation,
        generation: ProductBranchReferenceGeneration,
        commit: Arc<CompositeRuntimeWorldCommit>,
    ) -> Result<Self, ProductBranchReferenceSnapshotDenial> {
        if branch.owner_identity() != owner {
            return Err(ProductBranchReferenceSnapshotDenial::BranchOwnerMismatch);
        }
        if lifecycle.owner_identity() != owner {
            return Err(ProductBranchReferenceSnapshotDenial::LifecycleOwnerMismatch);
        }
        if commit.identity().owner_identity() != owner {
            return Err(ProductBranchReferenceSnapshotDenial::CommitOwnerMismatch);
        }
        if commit.basis().owner_identity() != owner {
            return Err(ProductBranchReferenceSnapshotDenial::BasisOwnerMismatch);
        }
        Ok(Self {
            owner,
            branch,
            lifecycle,
            generation,
            commit: Some(commit),
        })
    }

    pub(crate) const fn owner(&self) -> RuntimeWorldOwnerIdentity {
        self.owner
    }

    pub(crate) fn branch(&self) -> &ProductBranchIdentity {
        &self.branch
    }

    pub(crate) const fn lifecycle(&self) -> ProductBranchIncarnation {
        self.lifecycle
    }

    pub(crate) const fn generation(&self) -> ProductBranchReferenceGeneration {
        self.generation
    }

    pub(crate) fn commit(&self) -> &CompositeRuntimeWorldCommit {
        self.commit_owner()
    }

    /// Native output history at or before this commit can predate settlement.
    pub fn output_history_cutoff(&self) -> Option<worth_relational::facade::history::CommitId> {
        self.commit().output_history_cutoff()
    }

    /// The commit this image was captured at, shared: a reuse of this head
    /// installs the very commit the image names rather than looking it up.
    pub(crate) fn shared_commit(&self) -> Arc<CompositeRuntimeWorldCommit> {
        Arc::clone(self.commit_owner())
    }

    pub fn owner_identity(&self) -> RuntimeWorldOwnerIdentity {
        self.owner
    }

    pub fn branch_identity(&self) -> &ProductBranchIdentity {
        &self.branch
    }

    pub fn lifecycle_incarnation(&self) -> ProductBranchIncarnation {
        self.lifecycle
    }

    pub fn reference_generation(&self) -> ProductBranchReferenceGeneration {
        self.generation
    }

    pub fn selected_commit(&self) -> &CompositeCommitIdentity {
        self.commit_owner().identity()
    }

    pub fn basis(&self) -> &crate::basis::AdmittedCompositeRuntimeWorldBasis {
        self.commit_owner().basis()
    }

    /// Compares the complete captured reference, including exact component bases.
    /// This is immutable correspondence, not a promise that the head is current.
    pub fn matches_observation(&self, observation: &super::ProductBranchObservation) -> bool {
        self == observation.snapshot()
    }
}
