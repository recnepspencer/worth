//! One reference's protection, and the revisions its decisions are judged by.
use super::protection_gate::{
    verify_move_permit, BranchProtectionDenial, BranchProtectionState, MovedReference,
};
use super::{ProductBranchReferenceCell, ProductBranchReferenceCellDenial};
use super::{ProductBranchReferenceImage, ProductMovementPhase};
use crate::branch::FrontierTag;
use crate::identity::ProductBranchIncarnation;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use worth_proof::{ReferenceMoveDecision, ReferenceMoveKind};

mod workspace_lineage;
use workspace_lineage::WorkspacePublicationLineage;

/// The serving root and the revisions of installed references share a leaf
/// lock so an authority check sees both at the same instant.
#[derive(Debug, Default)]
pub(crate) struct ReferenceRevisions(Mutex<ReferenceRevisionState>);

#[derive(Debug, Default)]
struct ReferenceRevisionState {
    root: Option<SelectedProductRoot>,
    /// The root is being replaced, or its replacement's fate is not known.
    root_moving: bool,
    installed: HashMap<u64, u64>,
    workspace_lineage: WorkspacePublicationLineage,
}

#[derive(Debug)]
struct SelectedProductRoot {
    occurrence: ProductBranchIncarnation,
    adopted: bool,
}

impl ReferenceRevisions {
    fn set(&self, reference: ProductBranchIncarnation, revision: u64) {
        self.lock().installed.insert(reference.ordinal(), revision);
    }

    pub(crate) fn remove(&self, reference: ProductBranchIncarnation) {
        let mut state = self.lock();
        state.installed.remove(&reference.ordinal());
        if state
            .root
            .as_ref()
            .is_some_and(|root| root.occurrence == reference)
        {
            state.root = None;
        }
    }

    pub(crate) fn install_root(
        &self,
        occurrence: ProductBranchIncarnation,
        adopted: bool,
        workspace_predecessor: Option<(ProductBranchIncarnation, u64)>,
    ) {
        let mut state = self.lock();
        state
            .workspace_lineage
            .select(occurrence, workspace_predecessor);
        state.root = Some(SelectedProductRoot {
            occurrence,
            adopted,
        });
        state.root_moving = false;
    }

    /// While the root moves, no decision made on it authorizes another move.
    pub(crate) fn set_root_moving(&self, moving: bool) {
        self.lock().root_moving = moving;
    }

    pub(crate) fn root_occurrence(&self) -> Option<ProductBranchIncarnation> {
        self.lock().root.as_ref().map(|root| root.occurrence)
    }

    pub(crate) fn is_adopted_root(&self, occurrence: ProductBranchIncarnation) -> bool {
        self.lock()
            .root
            .as_ref()
            .is_some_and(|root| root.adopted && root.occurrence == occurrence)
    }

    /// Indexed workspace lineage admission, independent of commit history.
    pub(crate) fn continues_workspace_publication(
        &self,
        receiver: ProductBranchIncarnation,
        source: ProductBranchIncarnation,
        source_generation: u64,
    ) -> bool {
        let state = self.lock();
        !state.root_moving
            && state
                .root
                .as_ref()
                .is_some_and(|root| root.occurrence == receiver)
            && state.workspace_lineage.covers(
                receiver.ordinal(),
                source.ordinal(),
                source_generation,
            )
    }

    pub(crate) fn continues_workspace_fork_publication(
        &self,
        parent_ordinal: u64,
        source: ProductBranchIncarnation,
        source_generation: u64,
    ) -> bool {
        let state = self.lock();
        !state.root_moving
            && state
                .workspace_lineage
                .covers(parent_ordinal, source.ordinal(), source_generation)
    }

    fn serving_revision(&self, authority: u64) -> Option<u64> {
        let state = self.lock();
        let root = state.root.as_ref()?;
        if state.root_moving || root.occurrence.ordinal() != authority {
            return None;
        }
        state.installed.get(&authority).copied()
    }

    fn lock(&self) -> MutexGuard<'_, ReferenceRevisionState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What governs a reference: its rules, and the tag that makes it immutable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ReferencePolicyState {
    pub(crate) protection: BranchProtectionState,
    pub(crate) tag: Option<FrontierTag>,
}

/// Protection lives beside the image so adoption, which only reads both heads,
/// can hand it from the old root to the new one. Taken after an image lock.
#[derive(Debug, Clone, Default)]
pub(super) struct ReferencePolicy {
    state: Arc<Mutex<ReferencePolicyState>>,
    revisions: Arc<OnceLock<Arc<ReferenceRevisions>>>,
}

impl ReferencePolicy {
    fn lock(&self) -> MutexGuard<'_, ReferencePolicyState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The reference moved. Every decision made on it before is stale.
    pub(super) fn advanced(&self, image: &ProductBranchReferenceImage) {
        if let Some(revisions) = self.revisions.get() {
            revisions.set(
                image.snapshot.lifecycle(),
                image.snapshot.generation().get(),
            );
        }
    }

    /// Judge a move under the image's lock, which every other move needs.
    pub(super) fn admit(
        &self,
        image: &ProductBranchReferenceImage,
        kind: ReferenceMoveKind,
        decision: Option<&ReferenceMoveDecision>,
    ) -> Result<(), ProductBranchReferenceCellDenial> {
        self.judge(
            image.snapshot.lifecycle().ordinal(),
            image.snapshot.generation().get(),
            kind,
            decision,
        )
        .map_err(ProductBranchReferenceCellDenial::Protection)
    }

    fn judge(
        &self,
        ref_incarnation: u64,
        revision: u64,
        kind: ReferenceMoveKind,
        decision: Option<&ReferenceMoveDecision>,
    ) -> Result<(), BranchProtectionDenial> {
        let policy = *self.lock();
        verify_move_permit(
            MovedReference {
                ref_incarnation,
                revision,
                protection: policy.protection,
                tagged: policy.tag.is_some(),
            },
            kind,
            decision,
            |authority| self.revisions.get()?.serving_revision(authority),
        )
    }
}

/// Exclusive cell barrier held while a policy change is published. Proven
/// no effect clears it; unresolved or unwind keeps a recovery-required barrier.
#[must_use = "a policy change is finalized, or proven to have no effect"]
pub(crate) struct WorldProductPolicyPermit {
    cell: ProductBranchReferenceCell,
    next: ReferencePolicyState,
    armed: bool,
}

impl WorldProductPolicyPermit {
    pub(crate) const fn next(&self) -> ReferencePolicyState {
        self.next
    }

    pub(crate) fn finalize(mut self) -> ReferencePolicyState {
        self.settle(Some(self.next));
        self.next
    }

    pub(crate) fn proven_no_effect(mut self) {
        self.settle(None);
    }

    fn settle(&mut self, installed: Option<ReferencePolicyState>) {
        let mut current = self.cell.state.write();
        if let Some(next) = installed {
            *self.cell.policy.lock() = next;
        }
        if matches!(current.movement, ProductMovementPhase::ProtectionInFlight) {
            current.movement = ProductMovementPhase::Idle;
        }
        self.armed = false;
    }
}

impl Drop for WorldProductPolicyPermit {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut current = self.cell.state.write();
        if matches!(current.movement, ProductMovementPhase::ProtectionInFlight) {
            current.movement = ProductMovementPhase::ProtectionRecoveryRequired;
        }
    }
}

impl ProductBranchReferenceCell {
    /// The registry installed this cell among the Home's references.
    pub(crate) fn join(&self, revisions: &Arc<ReferenceRevisions>) {
        let image = self.state.read();
        let _ = self.policy.revisions.set(Arc::clone(revisions));
        self.policy.advanced(&image);
    }

    pub(crate) fn protection_state(&self) -> BranchProtectionState {
        self.policy.lock().protection
    }

    pub(crate) fn frontier_tag(&self) -> Option<FrontierTag> {
        self.policy.lock().tag
    }

    /// Whether the reference's rules allow this move now. Nothing is held: the
    /// move itself asks again under the lock.
    pub(crate) fn would_admit(
        &self,
        kind: ReferenceMoveKind,
        decision: Option<&ReferenceMoveDecision>,
    ) -> Result<(), BranchProtectionDenial> {
        let image = self.state.read();
        match self.policy.admit(&image, kind, decision) {
            Err(ProductBranchReferenceCellDenial::Protection(denial)) => Err(denial),
            Err(_) | Ok(()) => Ok(()),
        }
    }

    /// Judge a move while the caller's own guard keeps the head from moving.
    pub(crate) fn admit_guarded_move(
        &self,
        expected: &super::ProductBranchObservation,
        kind: ReferenceMoveKind,
        decision: Option<&ReferenceMoveDecision>,
    ) -> Result<(), BranchProtectionDenial> {
        self.policy.judge(
            expected.lifecycle_incarnation().ordinal(),
            expected.reference_generation().get(),
            kind,
            decision,
        )
    }

    /// Hand this reference's protection to the reference that replaces it. The
    /// caller's guards keep both heads still.
    pub(crate) fn hand_protection_to(&self, successor: &Self) {
        let handed = std::mem::take(&mut self.policy.lock().protection);
        successor.policy.lock().protection.receive(handed);
    }

    /// Bar every movement while a protection change is published.
    pub(crate) fn begin_protection_change(
        &self,
        rules: super::BranchProtection,
        decision: &ReferenceMoveDecision,
    ) -> Result<WorldProductPolicyPermit, ProductBranchReferenceCellDenial> {
        self.begin_policy_change(
            |policy, current| policy.admit(current, ReferenceMoveKind::Administer, Some(decision)),
            |mut state| {
                state.protection = BranchProtectionState {
                    rules,
                    epoch: state.protection.epoch.checked_add(1)?,
                };
                Some(state)
            },
        )
    }

    /// Bar every movement while this reference becomes a tag for good.
    pub(crate) fn begin_tagging(
        &self,
        expected: &super::ProductBranchObservation,
        tag: FrontierTag,
    ) -> Result<WorldProductPolicyPermit, ProductBranchReferenceCellDenial> {
        self.begin_policy_change(
            |policy, current| {
                if &current.snapshot != expected.snapshot() || policy.lock().tag.is_some() {
                    return Err(ProductBranchReferenceCellDenial::Protection(
                        BranchProtectionDenial::ImmutableTag,
                    ));
                }
                Ok(())
            },
            |state| {
                Some(ReferencePolicyState {
                    tag: Some(tag),
                    ..state
                })
            },
        )
    }

    fn begin_policy_change(
        &self,
        admit: impl FnOnce(
            &ReferencePolicy,
            &ProductBranchReferenceImage,
        ) -> Result<(), ProductBranchReferenceCellDenial>,
        change: impl FnOnce(ReferencePolicyState) -> Option<ReferencePolicyState>,
    ) -> Result<WorldProductPolicyPermit, ProductBranchReferenceCellDenial> {
        let mut current = self.state.write();
        if current.protection.is_none() {
            return Err(ProductBranchReferenceCellDenial::Retired);
        }
        if let Some(denial) = current.movement.denial() {
            return Err(denial);
        }
        admit(&self.policy, &current)?;
        let next = change(*self.policy.lock())
            .ok_or(ProductBranchReferenceCellDenial::GenerationExhausted)?;
        current.movement = ProductMovementPhase::ProtectionInFlight;
        Ok(WorldProductPolicyPermit {
            cell: self.clone(),
            next,
            armed: true,
        })
    }

    /// Recovery installs what the journal decided, without judging it again.
    pub(super) fn restore_policy(&self, recorded: ReferencePolicyState) {
        *self.policy.lock() = recorded;
    }
}
