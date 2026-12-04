//! A live view merged with its conditional clock's Signal timer, committed
//! rows first.
use std::sync::{Arc, Mutex, PoisonError};

use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::{
    application_query::ApplicationQueryIntent, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::{
    application_contribution::{
        WorthQueryAdvancementDenial, WorthQueryApplicationConditionalBinding,
    },
    primary_graph::{
        BackpressurePosture, BridgeLiveSubscriptionOptions, BridgeManagedSignalSubscription,
        BridgeManagedSignalSubscriptionDenial, BridgeManagedSignalSubscriptionOptions,
        DeliveryCoalescing, WorthQueryApplicationProjection,
        WorthQueryConditionalSignalSubscriptionDenial,
    },
};
use worth_runtime_bridge::facade::{BridgeConditionalCausalObservation, BridgeLiveDeliveryBatch};

use crate::application_home::owned_holds::{BranchRuntimeHold, OwnedRuntimeHold};

use super::{LiveSessionAffinity, SessionLiveObservation};
use crate::session::{
    QueryMarker, QueryRow, SessionScheduleDenial, WorthQueryHostSession,
    WorthQueryTypedLiveRefreshDenial, WorthQueryTypedLiveSubscription,
};
use crate::temporal_contribution::WorthQueryDesktopTemporalHomeBinding;

/// Settled Signal decisions of one conditional clock, from
/// [`SessionLiveObservation::subscribe_clock`]. Read them in order with a live
/// view through [`WorthQueryTypedLiveSubscription::refresh_with_clock`].
pub struct SessionLiveClock {
    affinity: LiveSessionAffinity,
    _registration: BranchRuntimeHold,
    signal: Arc<ClockSignalHold>,
}

struct ClockSignalHold(Mutex<ClockSignalState>);

enum ClockSignalState {
    Opening,
    Open(BridgeManagedSignalSubscription),
    Closed,
}

impl ClockSignalHold {
    fn lock(&self) -> std::sync::MutexGuard<'_, ClockSignalState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl OwnedRuntimeHold for ClockSignalHold {
    fn release(&self) {
        let released = std::mem::replace(&mut *self.lock(), ClockSignalState::Closed);
        drop(released);
    }
}

/// What one merged refresh delivered.
#[derive(Debug)]
pub enum SessionLiveCause<'live, Row> {
    /// A commit moved the view's observed facts.
    Commit(&'live [Row]),
    /// The clock settled Signal decisions and no commit was waiting.
    Timer(BridgeLiveDeliveryBatch<std::sync::Arc<BridgeConditionalCausalObservation>>),
}

#[derive(Debug)]
pub enum SessionLiveClockDenial {
    /// The clock was opened on another Home or branch.
    ForeignClock,
    /// The live view was opened on another Home or branch.
    ForeignView,
    /// The observed branch retired or its Home closed.
    BranchClosed,
    Schedule(SessionScheduleDenial),
    Subscription(WorthQueryConditionalSignalSubscriptionDenial),
    Execution(WorthQueryAdvancementDenial),
    Delivery(BridgeManagedSignalSubscriptionDenial),
    Refresh(WorthQueryTypedLiveRefreshDenial),
}

worth_query_admission::query_denial_report!(
    SessionLiveClockDenial, "query.host.live.clock", "The live view could not follow its clock.",
    match {
        Self::ForeignClock | Self::ForeignView => (Authorization),
        Self::BranchClosed => (NotFound),
        Self::Schedule(cause) => (from cause),
        Self::Subscription(_) => (Unavailable),
        Self::Execution(cause) => (from cause),
        Self::Delivery(_) => (Unavailable),
        Self::Refresh(cause) => (from cause),
    }
);

impl<Schema: ApplicationSchema, Program> SessionLiveObservation<'_, '_, Schema, Program> {
    /// Follow `Binding`'s installed clock on this Session's branch. The policy
    /// selects which settled Signal decisions arrive as timer causes.
    pub fn subscribe_clock<Binding>(&self) -> Result<SessionLiveClock, SessionLiveClockDenial>
    where
        Binding: WorthQueryApplicationConditionalBinding<Schema>,
        Binding::Installed: WorthQueryDesktopTemporalHomeBinding<Schema>,
    {
        let installed = self
            .session
            .home
            .graph_runtime()
            .conditional::<Binding>()
            .ok_or(SessionLiveClockDenial::Schedule(
                SessionScheduleDenial::TemporalBindingNotInstalled,
            ))?;
        let settings = &self.session.settings;
        let options = BridgeManagedSignalSubscriptionOptions {
            observation: self.policy,
            delivery: settings
                .live_delivery
                .unwrap_or(BridgeLiveSubscriptionOptions {
                    coalescing: DeliveryCoalescing::BoundedBatch(settings.live_buffer_capacity),
                    backpressure: BackpressurePosture::DropOldest,
                }),
        };
        let signal = Arc::new(ClockSignalHold(Mutex::new(ClockSignalState::Opening)));
        let hold: Arc<dyn OwnedRuntimeHold + Send + Sync> = signal.clone();
        let registration = self
            .session
            .home
            .holds()
            .register_branch(self.session.branch(), Arc::downgrade(&hold));
        // Registration precedes selection, so a concurrent close either denies
        // selection or marks this hold closed before we can install its cursor.
        let watch = self
            .session
            .schedule()
            .with_conditional_clock(installed.clock_handle(), |execution, clock| {
                clock.subscribe_signal(execution, options)
            })
            .map_err(SessionLiveClockDenial::Schedule)?
            .map_err(SessionLiveClockDenial::Subscription)?;
        let mut state = signal.lock();
        if matches!(*state, ClockSignalState::Closed) {
            return Err(SessionLiveClockDenial::BranchClosed);
        }
        *state = ClockSignalState::Open(watch);
        drop(state);
        Ok(SessionLiveClock {
            affinity: LiveSessionAffinity::of(self.session),
            _registration: registration,
            signal,
        })
    }
}

impl<Schema, Intent> WorthQueryTypedLiveSubscription<'_, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    /// [`Self::refresh`] merged with `clock`. The view, clock and session must
    /// share a Home and branch. A pending update from a landed commit takes
    /// precedence over a queued timer. A commit update or a refused refresh
    /// leaves the timer queued. An affinity refusal leaves the live view as is.
    pub fn refresh_with_clock<Program>(
        &mut self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
        clock: &SessionLiveClock,
    ) -> Result<Option<SessionLiveCause<'_, QueryRow<Schema, Intent>>>, SessionLiveClockDenial>
    {
        use SessionLiveClockDenial as Denial;
        if !self.affinity().matches(session) {
            return Err(Denial::ForeignView);
        }
        // Peek first so the refresh can see commits that landed before this timer.
        let timer = clock.funded(session, |watch, request| watch.read_one(request))?;
        let committed = self.refresh(session).map_err(Denial::Refresh)?.is_some();
        if committed {
            return Ok(self.current().map(SessionLiveCause::Commit));
        }
        let Some(timer) = timer else {
            return Ok(None);
        };
        clock.funded(session, |watch, request| watch.acknowledge(request, &timer))?;
        Ok(Some(SessionLiveCause::Timer(timer)))
    }
}

impl SessionLiveClock {
    /// Reports whether this watch has received its terminal branch-close outcome.
    pub fn check_open(&self) -> Result<(), SessionLiveClockDenial> {
        match &*self.signal.lock() {
            ClockSignalState::Open(_) => Ok(()),
            _ => Err(SessionLiveClockDenial::BranchClosed),
        }
    }

    fn funded<Schema: ApplicationSchema, Program, Output>(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
        operation: impl FnOnce(
            &BridgeManagedSignalSubscription,
            &ExecutionRequest<'_, '_>,
        ) -> Result<Output, BridgeManagedSignalSubscriptionDenial>,
    ) -> Result<Output, SessionLiveClockDenial> {
        if !self.affinity.matches(session) {
            return Err(SessionLiveClockDenial::ForeignClock);
        }
        let lease = session
            .open_lease(&session.fresh_scope())
            .map_err(SessionLiveClockDenial::Execution)?;
        let state = self.signal.lock();
        let ClockSignalState::Open(watch) = &*state else {
            return Err(SessionLiveClockDenial::BranchClosed);
        };
        operation(watch, &ExecutionRequest::leased(&lease))
            .map_err(SessionLiveClockDenial::Delivery)
    }
}
