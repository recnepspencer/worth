//! Re-admit installed readings on delivery and release their values at closure.
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock;

use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_execution::facade::primary_graph::{
    ObservationPolicy, WorthQuerySessionReading, WorthQuerySignalReadingArtifacts,
    WorthQuerySignalReadingReuse,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;

use super::{admit_branch, operate, BranchLiveObservation};
use crate::application_home::branch_catalog::BranchDenial;
use crate::application_home::owned_holds::{BranchRuntimeHold, OwnedRuntimeHold};
use crate::background::commit_watch::{WorthQueryCommitWatchDenial, WorthQueryCommitWatchGuard};
use crate::program::InstallableProgram;
use crate::session::{WorthQueryOwnedSession, WorthQueryOwnedSessionDenial, WorthQueryReadDenial};

type Root<S, R> = <<R as WorthQuerySessionReading<S>>::Root as RecordSelection>::Value;

#[derive(Debug)]
pub enum BranchReadingWatchDenial<Stopped> {
    Branch(BranchDenial),
    Reading(WorthQueryReadDenial<Stopped>),
    Notification(WorthQueryCommitWatchDenial),
    BranchClosed,
    ClockUnavailable,
    UnsupportedPolicy,
}

worth_query_admission::query_denial_report!(
    impl [Stopped: std::fmt::Debug + Send + Sync + 'static] BranchReadingWatchDenial<Stopped>,
    "query.host.branches.live_reading", "The branch reading could not be delivered.",
    match {
        Self::Branch(cause) => (from cause),
        Self::Reading(cause) => (from cause),
        Self::Notification(cause) => (from cause),
        Self::BranchClosed => (NotFound),
        Self::ClockUnavailable => (Unavailable),
        Self::UnsupportedPolicy => (InvalidInput),
    }
);

/// An installed reading's changed answer or the end of its branch occurrence.
#[derive(Debug)]
pub enum BranchReadingDelivery<T> {
    Value(Arc<T>),
    BranchClosed,
}

pub struct BranchReadingWatch<P, R>
where
    P: InstallableProgram,
    R: WorthQuerySessionReading<P::Schema>,
{
    session: WorthQueryOwnedSession<P::Schema, P>,
    branch: WorthQueryProductBranch,
    root: Root<P::Schema, R>,
    clock: WorthQueryAdmissionClock,
    hold: Arc<ReadingHold<R::Value>>,
    _registration: BranchRuntimeHold,
    delivered_close: bool,
}

impl<P: InstallableProgram + 'static> BranchLiveObservation<'_, '_, P> {
    /// Follow a parameterless installed reading. Equal values produce no wake.
    pub fn subscribe_reading<R>(
        &self,
        root: &Root<P::Schema, R>,
    ) -> Result<BranchReadingWatch<P, R>, BranchReadingWatchDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<P::Schema, Parameters = ()>,
        R::Value: PartialEq + Send + Sync + 'static,
        Root<P::Schema, R>: Clone,
    {
        use BranchReadingWatchDenial as Denial;
        if self.policy != ObservationPolicy::meaningful_change() {
            return Err(Denial::UnsupportedPolicy);
        }
        let session = &self.graph.session;
        let branch = self.graph.branch;
        let hold = Arc::new(ReadingHold::new());
        let owned: Arc<dyn OwnedRuntimeHold + Send + Sync> = hold.clone();
        let registration = session
            .home
            .holds()
            .register_branch(branch, Arc::downgrade(&owned));
        let contact = Arc::downgrade(&hold);
        let notified = session
            .home
            .commit_watch()
            .watch(
                session.home.holds(),
                session
                    .home
                    .graph_runtime()
                    .product_runtime()
                    .commit_pulse(),
                Arc::new(move || {
                    if let Some(hold) = contact.upgrade() {
                        hold.notify_commit();
                    }
                }),
            )
            .map_err(Denial::Notification)?;
        let view = BranchReadingWatch {
            session: session.clone().into_owned(),
            branch,
            root: root.clone(),
            clock: session.clock().clone(),
            hold,
            _registration: registration,
            delivered_close: false,
        };
        let initial = view.read()?;
        let mut state = view.hold.lock();
        if state.closed {
            return Err(Denial::BranchClosed);
        }
        state.value = Some(initial);
        state.notification = Some(notified);
        drop(state);
        Ok(view)
    }
}

impl<P, R> BranchReadingWatch<P, R>
where
    P: InstallableProgram + 'static,
    R: WorthQuerySessionReading<P::Schema, Parameters = ()>,
    R::Value: PartialEq + Send + Sync + 'static,
    Root<P::Schema, R>: Clone,
{
    /// Read the current authorized value.
    pub fn current(&self) -> Result<Arc<R::Value>, BranchReadingWatchDenial<R::Stopped>> {
        self.read()
    }

    /// Wait for a meaningful change or branch closure. A wake is only a cue
    /// to reauthorize and read the current branch.
    pub fn next(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<BranchReadingDelivery<R::Value>>, BranchReadingWatchDenial<R::Stopped>> {
        let start = self
            .clock
            .now_on_timeline()
            .ok_or(BranchReadingWatchDenial::ClockUnavailable)?;
        loop {
            let seen = {
                let state = self.hold.lock();
                if state.closed {
                    drop(state);
                    return self.closed_delivery();
                }
                state.committed
            };
            let answer = self.read();
            let mut state = self.hold.lock();
            if state.closed {
                drop(state);
                return self.closed_delivery();
            }
            let value = answer?;
            if state.value.as_ref().is_none_or(|last| **last != *value) {
                state.value = Some(value.clone());
                return Ok(Some(BranchReadingDelivery::Value(value)));
            }
            let now = self
                .clock
                .now_on_timeline()
                .ok_or(BranchReadingWatchDenial::ClockUnavailable)?;
            let remaining = timeout.saturating_sub(now.saturating_duration_since(start));
            if remaining.is_zero() {
                return Ok(None);
            }
            let (state, reached_deadline) = self
                .hold
                .changed
                .wait_timeout_while(state, remaining, |state| {
                    !state.closed && state.committed == seen
                })
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if reached_deadline.timed_out() && !state.closed && state.committed == seen {
                return Ok(None);
            }
        }
    }

    fn read(&self) -> Result<Arc<R::Value>, BranchReadingWatchDenial<R::Stopped>> {
        use BranchReadingWatchDenial as Denial;
        let state = self.hold.lock();
        if state.closed {
            drop(state);
            self.admit_closure()?;
            return Err(Denial::BranchClosed);
        }
        let previous = state.artifacts.clone();
        drop(state);
        let result = self
            .session
            .try_with_session(|session| {
                admit_branch(session, self.branch).map_err(Denial::Branch)?;
                let selected = session.for_branch(self.branch);
                if R::SIGNAL_TOPOLOGY.is_some() {
                    let reuse = previous.as_deref().map_or(
                        WorthQuerySignalReadingReuse::Standalone,
                        WorthQuerySignalReadingReuse::Previous,
                    );
                    super::signal_reading::read_signal::<P, R>(&selected, &self.root, reuse)
                        .map(|answer| (answer.value, Some(answer.artifacts)))
                        .map_err(Denial::Reading)
                } else {
                    selected
                        .read::<R>(&self.root, &())
                        .map(|value| (value, None))
                        .map_err(Denial::Reading)
                }
            })
            .map_err(|cause| match cause {
                WorthQueryOwnedSessionDenial::HomeClosed => Denial::BranchClosed,
                WorthQueryOwnedSessionDenial::Denied(cause) => cause,
            });
        let mut state = self.hold.lock();
        if state.closed {
            drop(state);
            self.admit_closure()?;
            return Err(Denial::BranchClosed);
        }
        let (value, artifacts) = result?;
        let previous = std::mem::replace(&mut state.artifacts, artifacts);
        drop(state);
        drop(previous);
        Ok(value)
    }

    // A live Home still governs disclosure of branch retirement. A closed
    // Home has released the watch, so there is no serving catalog to admit.
    fn admit_closure(&self) -> Result<(), BranchReadingWatchDenial<R::Stopped>> {
        match self.session.try_with_session(|session| {
            operate(session, |operation| operation.admit_reading().map(drop))
        }) {
            Ok(()) | Err(WorthQueryOwnedSessionDenial::HomeClosed) => Ok(()),
            Err(WorthQueryOwnedSessionDenial::Denied(cause)) => {
                Err(BranchReadingWatchDenial::Branch(cause))
            }
        }
    }

    fn closed_delivery(
        &mut self,
    ) -> Result<Option<BranchReadingDelivery<R::Value>>, BranchReadingWatchDenial<R::Stopped>> {
        self.admit_closure()?;
        Ok((!std::mem::replace(&mut self.delivered_close, true))
            .then_some(BranchReadingDelivery::BranchClosed))
    }
}

struct ReadingHold<T> {
    state: Mutex<ReadingState<T>>,
    changed: Condvar,
}

struct ReadingState<T> {
    committed: u64,
    closed: bool,
    value: Option<Arc<T>>,
    artifacts: Option<Arc<WorthQuerySignalReadingArtifacts>>,
    notification: Option<WorthQueryCommitWatchGuard>,
}

impl<T> ReadingHold<T> {
    fn new() -> Self {
        Self {
            state: Mutex::new(ReadingState {
                committed: 0,
                closed: false,
                value: None,
                artifacts: None,
                notification: None,
            }),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ReadingState<T>> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn notify_commit(&self) {
        let mut state = self.lock();
        state.committed = state.committed.wrapping_add(1);
        drop(state);
        self.changed.notify_all();
    }
}

impl<T> OwnedRuntimeHold for ReadingHold<T> {
    fn release(&self) {
        let mut state = self.lock();
        state.closed = true;
        let released = (
            state.value.take(),
            state.artifacts.take(),
            state.notification.take(),
        );
        drop(state);
        drop(released);
        self.changed.notify_all();
    }
}
