//! One undo or redo step of a personal workspace reference.
//!
//! The reference moves along its own first-parent line: back to a first-parent
//! ancestor of its head (undo) or forward to a retained commit that descends
//! from its head by first parents (redo). Which commit one step reaches is the
//! caller's: a modal group spans every commit it adopted. Relational moves its
//! branch head to that commit's retained root; World then installs the same
//! commit occurrence, rebased onto the moved component heads, at the next
//! generation. No commit is authored.
//!
//! On a durable Home the step is journaled before any component moves. The
//! reference stays fenced from the journal record until the moved head is
//! installed; if the step stops in between, the reference refuses every move
//! and reopen completes the step from the record.
use super::*;
use crate::branch::ProductBranchReferenceCellDenial as Cell;
use crate::durability::{
    WorldArtifactInput, WorldDurableArtifact, WorldDurablePublicationStop as Stop,
    WorldDurableSettlementStop as Settlement, WorldHeadInput,
};
use crate::lifecycle::ports::RuntimeWorldObservationService as _;
use crate::lifecycle::ProductBranchNavigationDenial as Denial;
use std::cell::Cell as Journaled;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableProductReferenceGeneration;
use worth_proof::ReferenceMoveKind;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;

mod head;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn navigate_product_branch(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        target: &ProductBranchObservation,
        principal: Option<crate::lifecycle::ProductNavigationPrincipal>,
        group_label: Option<std::sync::Arc<str>>,
    ) -> Result<ProductBranchObservation, Denial> {
        let kind = navigation_kind(expected, target, principal.as_ref())?;
        self.require_first_parent_line(request, expected, target, kind)?;
        let _operation = self
            .reserve_creation_operation()
            .map_err(|()| Denial::OwnerUnavailable)?;
        let _current = self
            .admit_product_branch_currentness(expected)
            .map_err(Denial::Branch)?;
        let cell = self
            .state
            .branches
            .branch_cell_by_lifecycle(expected.lifecycle_incarnation())
            .ok_or(Denial::HeadMoved)?;
        if let Some(principal) = &principal
            && !expected
                .move_decision()
                .is_some_and(|decision| decision.principal == principal.digest())
        {
            return Err(Denial::Protection(
                crate::branch::BranchProtectionDenial::PermitMismatch,
            ));
        }
        let mut admission = crate::head_move::admit_head_move(
            self.state.head_moves.get(),
            &crate::head_move::WorldHeadMove::selecting(
                expected.snapshot(),
                target.snapshot(),
                crate::head_move::WorldHeadMoveKind::Navigate,
            ),
        )
        .map_err(Denial::CrossBranch)?;
        // The rules are judged here, under the lock that also fences the
        // reference, so a protected reference refuses before anything moves.
        self.state
            .operation_control
            .before_product_compare_for_test();
        let permit = cell
            .begin_navigation(expected, kind, self.state.move_authority.get().is_some())
            .map_err(|loss| match loss.cell_denial() {
                Cell::Protection(protection) => Denial::Protection(*protection),
                Cell::MovementInFlight => Denial::Busy,
                Cell::RecoveryRequired => Denial::RecoveryRequired,
                _ => Denial::HeadMoved,
            })?;
        // A durable step's record carries the admitted plan in its member.
        let _offer = match self.state.durable.as_ref() {
            Some(binding) => admission
                .offer_durable(
                    binding,
                    worth_foundational::facade::WorldDurableJournal::Branches,
                )
                .map_err(Denial::Journal),
            None => Ok(None),
        };
        let _offer = match _offer {
            Ok(offer) => offer,
            Err(denial) => {
                permit.proven_no_effect();
                return Err(denial);
            }
        };
        let journaled = Journaled::new(false);
        let navigate = || {
            self.navigate_relational(request, expected, target, |relational| {
                let successor = self.navigated_head(expected, target, relational.clone())?;
                let observation = self.observe_navigation_successor(&successor)?;
                match self.journal_navigation(
                    request,
                    expected,
                    target,
                    principal,
                    group_label.clone(),
                ) {
                    Ok(recorded) => {
                        journaled.set(recorded);
                        if recorded
                            && self
                                .state
                                .operation_control
                                .stop_after_navigation_record_for_test()
                        {
                            return Err(Denial::RecoveryRequired);
                        }
                    }
                    Err(Ok(denial)) | Err(Err(denial)) => return Err(denial),
                }
                Ok((successor, observation))
            })
            .and_then(|prepared| prepared)
        };
        let (before, selected) = (
            expected.basis().signal_basis(),
            target.basis().signal_basis(),
        );
        let basis = self.state.signal.workspace_port();
        let prepared = if before.admission_identity() == selected.admission_identity()
            && !basis.has_cross_branch_selection(before)
        {
            navigate()
        } else {
            let retain = match self.state.signal.authored() {
                Some(authored) => authored
                    .source_port()
                    .retain_workspace_point_for_cell(request, before, selected)
                    .map_err(|_| Denial::Signal),
                None => Ok(()),
            };
            retain.and_then(|()| {
                basis
                    .select_workspace_point(request, before, selected, navigate)
                    .map_err(|_| Denial::Signal)
                    .and_then(std::convert::identity)
            })
        };
        let (successor, observation) = match prepared {
            Ok(prepared) => prepared,
            Err(_) if journaled.get() => return Err(Denial::RecoveryRequired),
            Err(Denial::RecoveryRequired) => return Err(Denial::RecoveryRequired),
            Err(denial) => {
                permit.proven_no_effect();
                return Err(denial);
            }
        };
        if let Some(label) = group_label {
            self.state
                .adopted_groups
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(
                    target.selected_commit().ordinal(),
                    crate::lifecycle::workspace_metadata::AdoptedWorkspaceGroup {
                        base: expected.selected_commit().ordinal(),
                        label: Some(label),
                    },
                );
        }
        permit.install(successor, &admission);
        admission.published();
        Ok(observation)
    }

    pub(super) fn adopt_workspace_gesture(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        candidate: &ProductBranchObservation,
        label: &str,
    ) -> Result<ProductBranchObservation, Denial> {
        use crate::branch::ProductBranchPurpose;
        use crate::lifecycle::ports::RuntimeWorldAncestryService as _;
        use crate::lifecycle::workspace_metadata::{
            group_label_is_valid, selects_workspace_gesture,
        };
        let branches = &self.state.branches;
        // Serialize with retirement so an unresolved move retains its fork
        // until readmission can install the selected components.
        let _lifecycle = branches
            .root_movement
            .try_lock()
            .map_err(|cause| match cause {
                std::sync::TryLockError::Poisoned(_) => Denial::RecoveryRequired,
                std::sync::TryLockError::WouldBlock => Denial::Busy,
            })?;
        let fork = branches
            .branch_cell_by_lifecycle(candidate.lifecycle_incarnation())
            .ok_or(Denial::HeadMoved)?;
        if branches.root_occurrence() == Some(expected.lifecycle_incarnation())
            || fork.purpose()
                != (ProductBranchPurpose::WorkspaceGesture {
                    parent_ordinal: expected.lifecycle_incarnation().ordinal(),
                })
            || !branches.is_fork_of(candidate, expected)
            || candidate.selected_commit().ordinal() <= expected.selected_commit().ordinal()
        {
            return Err(Denial::NotOnFirstParentLine);
        }
        if !group_label_is_valid(label)
            || !expected.move_decision().is_some_and(|decision| {
                selects_workspace_gesture(decision, candidate.selected_commit().ordinal(), label)
            })
        {
            return Err(Denial::Protection(
                crate::branch::BranchProtectionDenial::PermitMismatch,
            ));
        }
        self.admit_product_branch_currentness(candidate)
            .map_err(Denial::Branch)?
            .while_current((), |(), _| ())
            .map_err(|_| Denial::HeadMoved)?;
        let target = self
            .observe_redo_step(
                request,
                expected,
                candidate.selected_commit(),
                std::num::NonZeroUsize::MAX,
            )
            .map_err(|_| Denial::NotOnFirstParentLine)?;
        self.navigate_product_branch(request, expected, &target, None, Some(label.into()))
    }

    /// Record the step before any component moves. `Ok(false)` is a Home
    /// without a journal. `Err(Ok(_))` proves the record has no effect;
    /// `Err(Err(_))` leaves its fate unknown.
    fn journal_navigation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        target: &ProductBranchObservation,
        principal: Option<crate::lifecycle::ProductNavigationPrincipal>,
        group_label: Option<std::sync::Arc<str>>,
    ) -> Result<bool, Result<Denial, Denial>> {
        let Some(binding) = self.state.durable.as_ref() else {
            return Ok(false);
        };
        let next = expected
            .reference_generation()
            .advance()
            .map_err(|_| Ok(Denial::Retention))?;
        let subject = WorldHeadInput::from_observation(expected)
            .and_then(|recorded| {
                let selected = WorldHeadInput {
                    generation: DurableProductReferenceGeneration::from_recorded(next.get()),
                    ..WorldHeadInput::from_observation(target)?
                };
                WorldDurableArtifact::from_input(
                    WorldArtifactInput::Navigated {
                        expected: recorded,
                        selected,
                        publishing_incarnation: binding.binding().incarnation(),
                        movement: super::reference_policy::recorded_decision(expected),
                        principal,
                        group_label,
                    },
                    request,
                )
            })
            .map_err(|cause| Ok(Denial::Journal(cause)))?;
        match binding.publish_until_settled(&subject, request, None) {
            Ok(_) => Ok(true),
            Err(Settlement::Publication(Stop::Refused(refusal))) => {
                Err(Ok(Denial::Journal(refusal.into_cause())))
            }
            Err(Settlement::Publication(Stop::Busy | Stop::BlockedByPriorBarrier { .. })) => {
                Err(Ok(Denial::Busy))
            }
            Err(_) => Err(Err(Denial::RecoveryRequired)),
        }
    }

    /// Move the Relational branch head to the target's retained commit.
    fn navigate_relational<Prepared>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        target: &ProductBranchObservation,
        prepare: impl FnOnce(&AdmittedRelationalBranchBasis) -> Result<Prepared, Denial>,
    ) -> Result<Result<Prepared, Denial>, Denial> {
        let current = expected.basis().relational_basis();
        let retained = target.basis().relational_basis();
        if current.descriptor().reference().target() == retained.descriptor().reference().target() {
            return Ok(prepare(current));
        }
        self.state
            .relational_services()
            .lifecycle_port()
            .navigate_branch_preparing(request, current, retained, prepare)
            .map_err(|stop| match stop {
                worth_relational::facade::branch::RelationalBranchTransitionStop::Denied(
                    denial,
                ) => Denial::Relational(denial),
                _ => Denial::RecoveryRequired,
            })
    }
}

/// A reviewed selection must carry the decision for its exact merge commit.
fn navigation_kind(
    expected: &ProductBranchObservation,
    target: &ProductBranchObservation,
    principal: Option<&crate::lifecycle::ProductNavigationPrincipal>,
) -> Result<ReferenceMoveKind, Denial> {
    let Some(decision) = expected
        .move_decision()
        .filter(|decision| decision.scope.move_kind == ReferenceMoveKind::Merge)
    else {
        return Ok(ReferenceMoveKind::Navigate);
    };
    if principal.is_some()
        || target.merged_source().is_none()
        || !crate::branch::selects_reviewed_merge(decision, target.selected_commit().ordinal())
    {
        return Err(Denial::Protection(
            crate::branch::BranchProtectionDenial::PermitMismatch,
        ));
    }
    Ok(ReferenceMoveKind::Merge)
}
