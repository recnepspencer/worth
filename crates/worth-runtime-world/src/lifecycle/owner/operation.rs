use crate::branch::ProductBranchObservation;
use crate::lifecycle::RuntimeWorldInstant;
use crate::publication::{
    LoweredOwnerComponentPlan, NoEffectCause, NoEffectCompositePublication,
    ReservedAttemptCapacities, ReservedAttemptCapacityInputs, ReservedCompositePublicationAttempt,
    ResolvedExpectedProductHead, RuntimeWorldCancellationToken,
};

use super::RuntimeWorldOwnerRoot;

mod attempt;
mod call_admission;
#[path = "operation/creation_reservation.rs"]
mod creation_reservation;
mod home_transition;
mod home_transition_effect;
mod home_transition_resume;
mod home_transition_unopened;
mod open_attempt;
#[path = "operation/preparation_service.rs"]
mod preparation_service;
#[cfg(test)]
#[path = "operation/preparation_test_support.rs"]
mod preparation_test_support;
#[cfg(test)]
#[path = "operation/preparation_tests.rs"]
mod preparation_tests;
mod product_head;
mod publication_capacity;
mod reservation_steps;
mod source_admission;

pub(crate) use attempt::{
    RuntimeWorldOperationLedger, RuntimeWorldOperationLedgerState,
    RuntimeWorldOperationReservation, RuntimeWorldOperationState,
};
pub(crate) use publication_capacity::{
    ReservedPublicationAttemptCapacity, RuntimeWorldPublicationCapacityLedger,
};
use reservation_steps::{
    assemble_reserved_attempt, issue_publication_identities, reserve_publication_resources,
    ReservedAttemptAssembly,
};

struct ReservationContext<'a> {
    plan: LoweredOwnerComponentPlan,
    expected_head: ProductBranchObservation,
    cancellation: &'a RuntimeWorldCancellationToken,
    deadline: Option<RuntimeWorldInstant>,
    operation: RuntimeWorldOperationReservation,
    successor_observation_requested: bool,
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// The owner-only preparation transition. Identities and all bounded
    /// reservations are issued here; a lowered plan cannot reserve itself.
    pub(crate) fn reserve(
        &self,
        plan: LoweredOwnerComponentPlan,
        cancellation: &RuntimeWorldCancellationToken,
        deadline: Option<RuntimeWorldInstant>,
        successor_observation_requested: bool,
    ) -> Result<ReservedCompositePublicationAttempt, NoEffectCompositePublication> {
        let expected_head = plan.expected().expected().clone();
        self.validate_reservation_preconditions(&plan, &expected_head, cancellation, deadline)
            .map_err(|cause| {
                NoEffectCompositePublication::new(cause, Some(expected_head.clone()))
            })?;
        let operation = match self.reserve_operation_if_open_and_bootstrapped() {
            Ok(operation) => operation,
            Err(()) => {
                return Err(NoEffectCompositePublication::new(
                    NoEffectCause::OwnerUnavailable,
                    Some(expected_head),
                ))
            }
        };
        self.complete_reservation(ReservationContext {
            plan,
            expected_head,
            cancellation,
            deadline,
            operation,
            successor_observation_requested,
        })
    }

    fn complete_reservation(
        &self,
        context: ReservationContext<'_>,
    ) -> Result<ReservedCompositePublicationAttempt, NoEffectCompositePublication> {
        let ReservationContext {
            plan,
            expected_head,
            cancellation,
            deadline,
            operation,
            successor_observation_requested,
        } = context;
        if let Some(denied) = self.reservation_denial(&expected_head, cancellation, deadline) {
            return Err(denied);
        }
        let identities = issue_publication_identities(self).map_err(|cause| {
            NoEffectCompositePublication::new(cause, Some(expected_head.clone()))
        })?;
        if let Some(denied) = self.reservation_denial(&expected_head, cancellation, deadline) {
            return Err(denied);
        }
        let resources = reserve_publication_resources(
            self,
            &expected_head,
            &identities.commit_identity,
            Some(&identities.attempt_identity),
            successor_observation_requested,
            None,
        )
        .map_err(|cause| NoEffectCompositePublication::new(cause, Some(expected_head.clone())))?;
        if let Some(denied) = self.reservation_denial(&expected_head, cancellation, deadline) {
            return Err(denied);
        }
        if !self.current_product_head_is(&expected_head) {
            return Err(NoEffectCompositePublication::new(
                NoEffectCause::StaleExpectedProductHead,
                Some(expected_head.clone()),
            ));
        }
        Ok(assemble_reserved_attempt(ReservedAttemptAssembly {
            admitted_at: self.state.clock.now(),
            identities,
            resources,
            plan,
            expected_head,
            deadline,
            operation,
            head_moves: self.state.head_moves.get().cloned(),
        }))
    }

    fn validate_reservation_preconditions(
        &self,
        plan: &LoweredOwnerComponentPlan,
        expected: &crate::branch::ProductBranchObservation,
        cancellation: &RuntimeWorldCancellationToken,
        deadline: Option<RuntimeWorldInstant>,
    ) -> Result<(), NoEffectCause> {
        if let Some(cause) = self.pre_effect_denial(cancellation, deadline) {
            return Err(cause);
        }
        if expected.owner_identity() != self.owner_identity() {
            return Err(NoEffectCause::OwnerDeniedBeforeEffect);
        }
        if !plan.is_internally_consistent() {
            return Err(NoEffectCause::PreEffectFailure);
        }
        if !self.current_product_head_is(expected) {
            return Err(NoEffectCause::StaleExpectedProductHead);
        }
        if expected.reference_generation().advance().is_err() {
            return Err(NoEffectCause::ReferenceGenerationExhausted);
        }
        Ok(())
    }

    fn reservation_denial(
        &self,
        expected: &crate::branch::ProductBranchObservation,
        cancellation: &RuntimeWorldCancellationToken,
        deadline: Option<RuntimeWorldInstant>,
    ) -> Option<NoEffectCompositePublication> {
        self.pre_effect_denial(cancellation, deadline)
            .map(|cause| NoEffectCompositePublication::new(cause, Some(expected.clone())))
    }

    fn pre_effect_denial(
        &self,
        cancellation: &RuntimeWorldCancellationToken,
        deadline: Option<RuntimeWorldInstant>,
    ) -> Option<NoEffectCause> {
        if cancellation.check().is_err() {
            return Some(NoEffectCause::CancelledBeforeEffect);
        }
        deadline
            .filter(|deadline| self.state.clock.now().deadline_elapsed(*deadline))
            .map(|_| NoEffectCause::DeadlineBeforeEffect)
    }

    fn reserve_operation_if_open_and_bootstrapped(
        &self,
    ) -> Result<RuntimeWorldOperationReservation, ()> {
        self.reserve_operation_with_state(RuntimeWorldOperationState::Preparing)
    }

    pub(in crate::lifecycle) fn reserve_recovery_operation_if_open_and_bootstrapped(
        &self,
    ) -> Result<RuntimeWorldOperationReservation, ()> {
        self.reserve_operation_with_state(RuntimeWorldOperationState::Recovering)
    }

    fn reserve_operation_with_state(
        &self,
        initial_state: RuntimeWorldOperationState,
    ) -> Result<RuntimeWorldOperationReservation, ()> {
        let _calls = self
            .state
            .operation
            .call_exclusion
            .try_read()
            .map_err(|_| ())?;
        if !matches!(
            initial_state,
            RuntimeWorldOperationState::Preparing | RuntimeWorldOperationState::Recovering
        ) {
            return Err(());
        }
        let bootstrap = self
            .state
            .bootstrap
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !matches!(*bootstrap, super::RuntimeWorldBootstrapState::Performed) {
            return Err(());
        }
        let mut ledger = self
            .state
            .operation
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let close = self
            .state
            .close
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !self.owner_is_present()
            || (initial_state == RuntimeWorldOperationState::Preparing
                && self
                    .state
                    .branches
                    .root_recovery_required
                    .load(std::sync::atomic::Ordering::Acquire))
            || close.state() != super::super::close::RuntimeWorldCloseState::Open
        {
            return Err(());
        }
        let active = ledger.active.checked_add(1).ok_or(())?;
        let recovery_active = if initial_state == RuntimeWorldOperationState::Recovering {
            Some(ledger.recovery_active.checked_add(1).ok_or(())?)
        } else {
            None
        };
        ledger.active = active;
        if let Some(recovery_active) = recovery_active {
            ledger.recovery_active = recovery_active;
        }
        drop(close);
        drop(ledger);
        drop(bootstrap);
        Ok(if initial_state == RuntimeWorldOperationState::Recovering {
            self.state.operation.recovering_reservation()
        } else {
            self.state.operation.preparing_reservation()
        })
    }

    fn is_open_and_bootstrapped(&self) -> bool {
        if !self.owner_is_present() {
            return false;
        }
        let bootstrap = self
            .state
            .bootstrap
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !matches!(*bootstrap, super::RuntimeWorldBootstrapState::Performed) {
            return false;
        }
        self.state
            .close
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .state()
            == super::super::close::RuntimeWorldCloseState::Open
    }
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn is_open_and_bootstrapped_for_creation(&self) -> bool {
        self.is_open_and_bootstrapped()
    }

    pub(super) fn reserve_creation_operation(
        &self,
    ) -> Result<RuntimeWorldOperationReservation, ()> {
        self.reserve_operation_if_open_and_bootstrapped()
    }
}
