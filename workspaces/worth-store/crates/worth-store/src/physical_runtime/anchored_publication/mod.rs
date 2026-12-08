//! Cooperative custody of one admitted anchored publication.
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use worth_execution::{ExecutionInterruptionView, MapKernelStop};

use super::ServingPhysicalRuntime;

mod custody;
mod mutation;
pub(super) mod retention;

pub(super) use custody::{AnchoredPublicationOp, Recovery, Resume, Stopped};
pub(super) use mutation::{
    cancel_unstarted, prepared_identity, AcceptedMutation, UnstartedCancellation,
};

/// The two publication doors share custody and scheduling. Their prepared
/// inputs, accepted steps, and criteria for selected completion are distinct.
pub(super) trait AnchoredPublicationKind: Sized {
    type Identity: Copy;
    type Owner;
    type Plan;
    type Progress;
    type Retired;
    type Receiver<'a>;
    type Context<'a>;
    type Completion;
    type Failure;

    const POLL_AFTER_SUBMIT: bool;
    const PENDING_WHEN_STOPPED: bool;

    fn require_receiver(
        publication: &Publication<Self>,
        receiver: &Self::Receiver<'_>,
    ) -> Result<(), Self::Failure>;
    fn has_accepted(progress: &Self::Progress) -> bool;
    fn submit(
        publication: &Arc<Publication<Self>>,
        receiver: &Self::Receiver<'_>,
        context: Self::Context<'_>,
        plan: Self::Plan,
        interruption: Option<Arc<ExecutionInterruptionView>>,
    ) -> Result<(), Self::Failure>;
    fn poll(
        publication: &Publication<Self>,
        receiver: &Self::Receiver<'_>,
    ) -> Result<Settlement, Self::Failure>;
    fn completion(
        state: &Publication<Self>,
        settlement: Settlement,
    ) -> Result<Option<Self::Completion>, Self::Failure>;
    fn retire_on_stop(state: &mut State<Self>) -> Self::Retired;
    fn retire(publication: &Publication<Self>);
    fn stopped() -> Self::Failure;
    fn panicked() -> Self::Failure;
    fn request_stopped(cause: MapKernelStop) -> Self::Failure;
}

pub(super) struct Publication<K: AnchoredPublicationKind> {
    pub(super) identity: K::Identity,
    pub(super) owner: Weak<Mutex<K::Owner>>,
    state: Mutex<State<K>>,
}

pub(super) struct State<K: AnchoredPublicationKind> {
    pub(super) progress: K::Progress,
    pub(super) plan: Option<K::Plan>,
    pub(super) interruption: Option<Arc<ExecutionInterruptionView>>,
    pub(super) preparing: bool,
    pub(super) stopped: bool,
    pub(super) live: bool,
    custody: custody::Custody<K>,
    recovery_alive: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Settlement {
    Pending,
    Settled,
}

pub(super) enum Step<K: AnchoredPublicationKind> {
    Pending(AnchoredPublicationOp<K>),
    Ready(AnchoredPublicationOp<K>),
    Completed(K::Completion),
    Failed(Stopped<K>, K::Failure),
}

pub(super) enum StoppedPoll<K: AnchoredPublicationKind> {
    Pending(Stopped<K>),
    Settled(Stopped<K>),
    Failed(Stopped<K>, K::Failure),
}

impl<K: AnchoredPublicationKind> Publication<K> {
    pub(super) fn state(&self) -> MutexGuard<'_, State<K>> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn stop(&self) {
        let (plan, interruption, retired) = {
            let mut state = self.state();
            state.stopped = true;
            (
                state.plan.take(),
                state.interruption.take(),
                K::retire_on_stop(&mut state),
            )
        };
        drop(plan);
        drop(retired);
        drop(interruption);
    }

    fn advance(
        self: &Arc<Self>,
        receiver: &K::Receiver<'_>,
        context: K::Context<'_>,
    ) -> Result<(Settlement, Option<K::Completion>), K::Failure> {
        K::require_receiver(self, receiver)?;
        let accepted = K::has_accepted(&self.state().progress);
        let settlement = if accepted {
            let settlement = K::poll(self, receiver)?;
            if settlement == Settlement::Pending && !K::PENDING_WHEN_STOPPED && self.state().stopped
            {
                return Err(K::stopped());
            }
            settlement
        } else {
            if let Err(cause) = self.submit(receiver, context) {
                self.retire_failed_preparation();
                return Err(cause);
            }
            if K::POLL_AFTER_SUBMIT {
                K::poll(self, receiver)?
            } else {
                Settlement::Pending
            }
        };
        Ok((settlement, K::completion(self, settlement)?))
    }

    fn retire_failed_preparation(&self) {
        let no_accepted_step = !K::has_accepted(&self.state().progress);
        if no_accepted_step {
            K::retire(self);
        }
    }

    fn submit(
        self: &Arc<Self>,
        receiver: &K::Receiver<'_>,
        context: K::Context<'_>,
    ) -> Result<(), K::Failure> {
        let (plan, interruption) = {
            let mut state = self.state();
            if state.stopped {
                return Err(K::stopped());
            }
            let plan = state.plan.take().ok_or_else(K::stopped)?;
            state.preparing = true;
            (plan, state.interruption.clone())
        };
        let _preparing = Preparing(self);
        check_request(interruption.as_deref()).map_err(K::request_stopped)?;
        K::submit(self, receiver, context, plan, interruption)
    }
}

struct Preparing<'a, K: AnchoredPublicationKind>(&'a Publication<K>);

impl<K: AnchoredPublicationKind> Drop for Preparing<'_, K> {
    fn drop(&mut self) {
        let stopped = {
            let mut state = self.0.state();
            state.preparing = false;
            state.stopped
        };
        if stopped {
            self.0.stop();
        }
    }
}

pub(super) fn check_request(view: Option<&ExecutionInterruptionView>) -> Result<(), MapKernelStop> {
    view.map_or(Ok(()), ExecutionInterruptionView::check_live)
}

pub(super) fn enter_admission(
    runtime: &ServingPhysicalRuntime,
) -> Result<super::shutdown::InFlightOpGuard<'_>, super::PhysicalMutationIdempotencyIssuanceDenial>
{
    runtime
        .enter_serving_operation()
        .map_err(super::PhysicalMutationIdempotencyIssuanceDenial::Shutdown)
}
