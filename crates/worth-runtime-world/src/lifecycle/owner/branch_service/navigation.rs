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
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableProductReferenceGeneration;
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
    ) -> Result<ProductBranchObservation, Denial> {
        self.require_first_parent_line(request, expected, target)?;
        if expected.basis().signal_basis().observation()
            != target.basis().signal_basis().observation()
        {
            return Err(Denial::SignalComponentChanged);
        }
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
        // The rules are judged here, under the lock that also fences the
        // reference, so a protected reference refuses before anything moves.
        let permit = cell
            .begin_navigation(expected)
            .map_err(|loss| match loss.cell_denial() {
                Cell::Protection(protection) => Denial::Protection(*protection),
                Cell::MovementInFlight => Denial::Busy,
                Cell::RecoveryRequired => Denial::RecoveryRequired,
                _ => Denial::HeadMoved,
            })?;
        let journaled = match self.journal_navigation(request, expected, target) {
            Ok(journaled) => journaled,
            Err(Ok(denial)) => {
                permit.proven_no_effect();
                return Err(denial);
            }
            Err(Err(unresolved)) => {
                drop(permit);
                return Err(unresolved);
            }
        };
        // The fence keeps the head still while Relational moves its branch.
        let relational = match self.navigate_relational(request, expected, target) {
            Ok(relational) => relational,
            // The journal holds the step, or Relational's own fate is
            // unknown: the reference stays fenced and reopen settles it.
            Err(_) if journaled => return Err(Denial::RecoveryRequired),
            Err(Denial::RecoveryRequired) => {
                drop(permit);
                return Err(Denial::RecoveryRequired);
            }
            Err(denial) => {
                permit.proven_no_effect();
                return Err(denial);
            }
        };
        let target_commit = target.snapshot().shared_commit();
        let installed = self
            .navigated_head(expected, target_commit, relational)
            .map_err(|denial| (denial, None))
            .and_then(|successor| {
                permit
                    .install(successor)
                    .map_err(|(permit, _)| (Denial::HeadMoved, Some(permit)))
            });
        match installed {
            Ok(_) => cell
                .observe(&self.state.history, &self.state.retention)
                .map_err(|denial| Denial::Branch(super::map_observation_denial(denial))),
            // Both the journal and Relational hold the step; reopen installs it.
            Err(_) if journaled => Err(Denial::RecoveryRequired),
            Err((cause, permit)) => {
                let denial = self.restore_relational(request, expected, cause);
                match (permit, &denial) {
                    (Some(permit), Denial::RecoveryRequired) => drop(permit),
                    (Some(permit), _) => permit.proven_no_effect(),
                    (None, _) => {}
                }
                Err(denial)
            }
        }
    }

    /// Record the step before any component moves. `Ok(false)` is a Home
    /// without a journal. `Err(Ok(_))` proves the record has no effect;
    /// `Err(Err(_))` leaves its fate unknown.
    fn journal_navigation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        target: &ProductBranchObservation,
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
    fn navigate_relational(
        &self,
        request: &ExecutionRequest<'_, '_>,
        expected: &ProductBranchObservation,
        target: &ProductBranchObservation,
    ) -> Result<AdmittedRelationalBranchBasis, Denial> {
        let current = expected.basis().relational_basis();
        let retained = target.basis().relational_basis();
        if current.descriptor().reference().target() == retained.descriptor().reference().target() {
            return Ok(current.clone());
        }
        self.state
            .relational_services()
            .lifecycle_port()
            .navigate_branch(request, current, retained)
            .map_err(|stop| match stop {
                worth_relational::facade::branch::RelationalBranchTransitionStop::Denied(
                    denial,
                ) => Denial::Relational(denial),
                _ => Denial::RecoveryRequired,
            })
    }
}
