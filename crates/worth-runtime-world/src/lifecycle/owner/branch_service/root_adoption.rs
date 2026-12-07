//! World selects one actual product reference as the serving root.
use super::*;
use crate::branch::registry::ProductBranchRegistry;
use crate::branch::{BranchProtectionDenial, ProductBranchPurpose, TagName, WorkspaceCustodyMode};
use crate::durability::{
    WorldArtifactInput, WorldDurableArtifact, WorldDurablePublicationStop,
    WorldDurableSettlementStop, WorldHeadInput,
};
use crate::history::FastForwardRelation;
use crate::lifecycle::ports::{
    RuntimeWorldAncestryService as _, RuntimeWorldObservationService as _,
};
use crate::lifecycle::ProductRootAdoptionDenial as Denial;
use std::sync::atomic::Ordering;
use worth_execution::ExecutionRequest;
use worth_proof::ReferenceMoveKind;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn adopt_product_root(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        candidate: &ProductBranchObservation,
        group_label: Option<&str>,
    ) -> Result<(), Denial> {
        let group = group_label
            .filter(|_| candidate.selected_commit() != expected.selected_commit())
            .map(|label| {
                let label = (!label.is_empty()
                    && crate::lifecycle::workspace_metadata::group_label_is_valid(label))
                .then(|| std::sync::Arc::from(label));
                crate::lifecycle::workspace_metadata::AdoptedWorkspaceGroup {
                    base: expected.selected_commit().ordinal(),
                    label,
                }
            });
        // A present empty wire label represents an anonymous group.
        let group_label = group.as_ref().map(|group| {
            group
                .label
                .clone()
                .unwrap_or_else(|| std::sync::Arc::from(""))
        });
        let install_group = || {
            if let Some(group) = group {
                self.state
                    .adopted_groups
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(candidate.selected_commit().ordinal(), group);
            }
        };
        if TagName::of_reference(candidate.branch_identity().name()).is_some() {
            return Err(Denial::Protection(BranchProtectionDenial::ImmutableTag));
        }
        let branches = &self.state.branches;
        if branches.root_recovery_required.load(Ordering::Acquire) {
            return Err(Denial::RecoveryRequired);
        }
        let _operation = self
            .reserve_creation_operation()
            .map_err(|()| Denial::OwnerUnavailable)?;
        let _movement = branches
            .root_movement
            .try_lock()
            .map_err(|cause| match cause {
                std::sync::TryLockError::Poisoned(_) => Denial::RecoveryRequired,
                std::sync::TryLockError::WouldBlock => Denial::Busy,
            })?;
        if branches.root_recovery_required.load(Ordering::Acquire) {
            return Err(Denial::RecoveryRequired);
        }
        if branches.root_occurrence() != Some(expected.lifecycle_incarnation()) {
            return Err(Denial::RootReplaced);
        }
        let source = self
            .admit_product_branch_currentness(expected)
            .map_err(Denial::Branch)?;
        let target = self
            .admit_product_branch_currentness(candidate)
            .map_err(Denial::Branch)?;
        // The root moves along first parents only. A candidate that reaches the
        // root's head through a merged parent would drop it from the mainline.
        let advance = self
            .fast_forward_relation(request, expected, candidate, None)
            .map_err(Denial::Ancestry)?;
        let admitted = match advance.relation() {
            FastForwardRelation::FastForward => true,
            // A fork that shares its source's commit replaces the reference only.
            FastForwardRelation::AlreadyCurrent => branches.is_fork_of(candidate, expected),
            FastForwardRelation::NotFirstParent => false,
        };
        if !admitted {
            return Err(Denial::CandidateSourceMismatch);
        }
        let cells = [expected, candidate]
            .map(|observed| branches.branch_cell_by_lifecycle(observed.lifecycle_incarnation()));
        let [Some(root), Some(successor)] = cells else {
            return Err(Denial::RootReplaced);
        };
        let durable = self
            .state
            .durable
            .as_ref()
            .map(|binding| {
                WorldDurableArtifact::from_input(
                    WorldArtifactInput::RootAdopted {
                        expected: WorldHeadInput::from_observation(expected)?,
                        selected: WorldHeadInput::from_observation(candidate)?,
                        publishing_incarnation: binding.binding().incarnation(),
                        movement: super::reference_policy::recorded_decision(expected),
                        group_label,
                    },
                    request,
                )
                .map(|subject| (binding, subject))
            })
            .transpose()
            .map_err(Denial::Durable)?;
        let workspace_predecessor = matches!(
            successor.purpose(),
            ProductBranchPurpose::WorkspaceGesture { .. }
        )
        .then(|| {
            (
                expected.lifecycle_incarnation(),
                expected.reference_generation().get(),
            )
        });
        // The adopted reference keeps selecting its head; the provider still
        // judges the move, and a durable record carries its plan.
        let mut admitted = crate::head_move::admit_head_move(
            self.state.head_moves.get(),
            &crate::head_move::WorldHeadMove::selecting(
                candidate.snapshot(),
                candidate.snapshot(),
                crate::head_move::WorldHeadMoveKind::AdoptRoot,
            ),
        )
        .map_err(|_| Denial::RootReplaced)?;
        let _offer = match &durable {
            Some((binding, _)) => admitted
                .offer_durable(
                    binding,
                    worth_foundational::facade::WorldDurableJournal::Branches,
                )
                .map_err(Denial::Durable)?,
            None => None,
        };
        let install = || {
            install_group();
            root.hand_protection_to(&successor);
            branches.install_root(
                candidate.lifecycle_incarnation(),
                true,
                workspace_predecessor,
                Some(candidate.selected_commit().ordinal()),
            );
        };
        source
            .while_both_current(target, (), |(), _, _| {
                request.check_live().map_err(Denial::Stopped)?;
                if successor.frontier_tag().is_some() {
                    return Err(Denial::Protection(BranchProtectionDenial::ImmutableTag));
                }
                if let ProductBranchPurpose::WorkspaceGesture { parent_ordinal } =
                    successor.purpose()
                {
                    if parent_ordinal != expected.lifecycle_incarnation().ordinal() {
                        return Err(Denial::CandidateSourceMismatch);
                    }
                    if root.protection_state().rules.custody_mode()
                        != WorkspaceCustodyMode::Personal
                    {
                        return Err(Denial::Protection(
                            BranchProtectionDenial::NavigationForbidden,
                        ));
                    }
                }
                // Both heads are held still here, so this is the instant the
                // root's rules are judged and, below, handed on.
                root.admit_guarded_move(
                    expected,
                    ReferenceMoveKind::FastForward,
                    expected.move_decision(),
                )
                .map_err(Denial::Protection)?;
                if let Some((binding, subject)) = durable {
                    let mut publication = RootPublicationFence::new(branches);
                    match binding.publish_until_settled(&subject, request, None) {
                        Ok(_) => {
                            install();
                            publication.resolve();
                            return Ok(());
                        }
                        Err(WorldDurableSettlementStop::Publication(
                            WorldDurablePublicationStop::Refused(cause),
                        )) => {
                            publication.resolve();
                            return Err(Denial::Durable(cause.into_cause()));
                        }
                        Err(WorldDurableSettlementStop::Publication(
                            WorldDurablePublicationStop::Busy
                            | WorldDurablePublicationStop::BlockedByPriorBarrier { .. },
                        )) => {
                            publication.resolve();
                            return Err(Denial::Busy);
                        }
                        Err(_) => return Err(Denial::RecoveryRequired),
                    }
                }
                install();
                Ok(())
            })
            .map_err(|_| Denial::HeadMoved)??;
        admitted.published();
        Ok(())
    }
}

/// Once submission is possible an unwind is indistinguishable from an
/// unresolved journal append. Only a known fate permits serving to resume.
/// Until then no decision made on the root being replaced authorizes a move.
struct RootPublicationFence<'a>(&'a ProductBranchRegistry, bool);
impl<'a> RootPublicationFence<'a> {
    fn new(branches: &'a ProductBranchRegistry) -> Self {
        branches.set_root_moving(true);
        Self(branches, false)
    }

    fn resolve(&mut self) {
        self.0.set_root_moving(false);
        self.1 = true;
    }
}

impl Drop for RootPublicationFence<'_> {
    fn drop(&mut self) {
        if !self.1 {
            self.0.root_recovery_required.store(true, Ordering::Release);
        }
    }
}
