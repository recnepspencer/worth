//! The single admission every product head move passes before it publishes.
//!
//! A Home may install one cross-branch provider. Each head move asks it for a
//! plan with [`admit_head_move`], the only constructor of [`HeadMoveAdmission`].
//! Every function that changes which commit a reference selects, creates a
//! referenced branch or retires one requires that witness, so no head-moving
//! path compiles without passing admission. A durable move carries the plan's
//! entry in its own WAL member; the member's fate settles the plan.
mod durable;
pub(crate) mod providers;
pub(crate) use providers::HeadMoveProviders;
pub(crate) mod blobs;

pub use durable::HeadMoveFollowerScope;
pub use durable::WorldHeadMoveFollower;
use std::sync::Arc;
use worth_relational::facade::history::{BranchId, CommitId};

use crate::identity::CompositeCommitIdentity;

/// Which kind of head move is being admitted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorldHeadMoveKind {
    /// A new commit authored on the branch. `relational` names its Relational
    /// commit when the commit changed Relational data.
    Commit { relational: Option<CommitId> },
    /// Undo or redo to a commit history already retains.
    Navigate,
    /// The branch adopts another retained commit as its root.
    AdoptRoot,
    /// A new branch selecting the commit `inherits` names on its parent. The
    /// move's `head` is the new branch's own head once it exists.
    Fork {
        parent: BranchId,
        inherits: CompositeCommitIdentity,
    },
    /// A new branch with no parent.
    Root,
    /// The branch stops being selectable.
    Retire,
}

/// One proposed head move, named by the Relational branch it changes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorldHeadMove {
    pub branch: BranchId,
    /// The selected commit after the move; `None` when the branch retires.
    pub head: Option<CompositeCommitIdentity>,
    pub kind: WorldHeadMoveKind,
    /// The Relational basis of a retained head the move selects, so a
    /// provider can map a head it has not seen, such as one selected before
    /// it was installed. `None` for commits and retirements.
    pub selected: Option<worth_relational::facade::branch::AdmittedRelationalBranchBasis>,
}

impl WorldHeadMove {
    /// `moving` selects `selected` after the move.
    pub(crate) fn selecting(
        moving: &crate::branch::ProductBranchReferenceSnapshot,
        selected: &crate::branch::ProductBranchReferenceSnapshot,
        kind: WorldHeadMoveKind,
    ) -> Self {
        Self {
            branch: relational_branch(moving),
            head: Some(*selected.selected_commit()),
            kind,
            selected: Some(selected.basis().relational_basis().clone()),
        }
    }

    /// The same move naming the head it publishes, such as a new branch's
    /// own head once its creation is prepared.
    pub(crate) fn heading(mut self, head: CompositeCommitIdentity) -> Self {
        self.head = Some(head);
        self
    }
}

/// A fork of `source` onto the Relational branch its creation plan forks to,
/// or onto the source's own branch when the plan reuses it exactly.
pub(crate) fn planned_fork_head_move(
    source: &crate::branch::ProductBranchObservation,
    fork_target: Option<&BranchId>,
) -> WorldHeadMove {
    let parent = relational_branch(source.snapshot());
    let branch = match fork_target {
        Some(target) => {
            let runtime = source
                .basis()
                .relational_basis()
                .descriptor()
                .runtime_instance_id();
            BranchId(
                worth_relational::facade::branch::relational_branch_reference_name(
                    runtime, &target.0,
                ),
            )
        }
        None => parent.clone(),
    };
    let inherits = *source.snapshot().selected_commit();
    WorldHeadMove {
        branch,
        head: Some(inherits),
        kind: WorldHeadMoveKind::Fork { parent, inherits },
        selected: Some(source.basis().relational_basis().clone()),
    }
}

/// The Relational branch a product reference's head is admitted on, named by
/// its exact reference observation, as a proposal on that branch names it.
pub(crate) fn relational_branch(head: &crate::branch::ProductBranchReferenceSnapshot) -> BranchId {
    observed_branch(head.basis().relational_basis())
}

/// The reference-observation name of the branch a basis was admitted on.
pub fn observed_branch(
    basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
) -> BranchId {
    BranchId(
        basis
            .descriptor()
            .reference()
            .branch_id()
            .as_str()
            .to_owned(),
    )
}

/// A provider's refusal. The head does not move.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorldHeadMoveRefusal {
    pub code: Arc<str>,
    pub detail: String,
}

/// What became of a planned head move.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldHeadMoveFate {
    Published,
    ProvenNoEffect,
    /// The move's publication fate is unknown until the Home reopens.
    Unresolved,
}

/// A provider's plan for one admitted move, settled exactly once.
pub trait WorldHeadMovePlan: std::fmt::Debug + Send + Sync {
    /// The bytes a durable Home publishes in the move's WAL member.
    fn entry(&self) -> Vec<u8>;
    fn settle(self: Box<Self>, fate: WorldHeadMoveFate);
}

/// Installed by the composing Home before it serves head moves.
pub trait RuntimeWorldHeadMoveProvider: std::fmt::Debug + Send + Sync {
    fn admit(
        &self,
        head_move: &WorldHeadMove,
    ) -> Result<Box<dyn WorldHeadMovePlan>, WorldHeadMoveRefusal>;
}

/// The installed provider, shared by every head move of one World.
pub(crate) type HeadMoveProvider = Arc<dyn RuntimeWorldHeadMoveProvider>;

/// Witness that a head move passed the installed provider. A dropped
/// admission whose plan was not published settles it as having no effect.
#[must_use = "an admitted head move is published or dropped without effect"]
#[derive(Debug)]
pub(crate) struct HeadMoveAdmission {
    plan: Option<Box<dyn WorldHeadMovePlan>>,
    _blob_hold: Option<Arc<crate::global_relational::blobs::BlobHeadMoveHold>>,
}

/// Asks the installed provider, if any, to admit `head_move`.
pub(crate) fn admit_head_move(
    providers: Option<&Arc<HeadMoveProviders>>,
    head_move: &WorldHeadMove,
) -> Result<HeadMoveAdmission, WorldHeadMoveRefusal> {
    providers.map_or_else(
        || Ok(readmitted_head()),
        |providers| providers.admit(head_move),
    )
}

/// A head restored from durable truth while the Home readmits. Nothing is
/// planned: the provider is rebuilt from the readmitted heads afterwards.
pub(crate) fn readmitted_head() -> HeadMoveAdmission {
    HeadMoveAdmission {
        plan: None,
        _blob_hold: None,
    }
}

/// Admission on a Home without an installed provider, for owner unit tests.
#[cfg(test)]
pub(crate) fn without_provider() -> HeadMoveAdmission {
    HeadMoveAdmission {
        plan: None,
        _blob_hold: None,
    }
}

/// The Home's first root, bootstrapped before any provider can be installed:
/// a provider is installed from the heads that already exist.
pub(crate) fn bootstrap_root() -> HeadMoveAdmission {
    HeadMoveAdmission {
        plan: None,
        _blob_hold: None,
    }
}

/// A reference that stops moving while still selecting its head, so its
/// contributions stay active. Nothing is planned.
pub(crate) fn head_unchanged() -> HeadMoveAdmission {
    HeadMoveAdmission {
        plan: None,
        _blob_hold: None,
    }
}

impl HeadMoveAdmission {
    /// The move took effect in memory, with no durable member of its own.
    pub(crate) fn published(mut self) {
        self.settle(WorldHeadMoveFate::Published);
    }

    pub(super) fn take_plan(&mut self) -> Option<Box<dyn WorldHeadMovePlan>> {
        self.plan.take()
    }

    fn settle(&mut self, fate: WorldHeadMoveFate) {
        if let Some(plan) = self.plan.take() {
            plan.settle(fate);
        }
    }
}

impl Drop for HeadMoveAdmission {
    fn drop(&mut self) {
        self.settle(WorldHeadMoveFate::ProvenNoEffect);
    }
}
