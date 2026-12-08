use std::{num::NonZeroUsize, time::Duration};

use tokio::time::Instant;
use worth_query_decl::facade::application_schema::observed::WorthObservedChannel;
use worth_query_host::{
    facade::{
        application_contribution::WorthQueryApplicationConditionalBinding,
        observed::ObservedDenial,
        temporal_contribution::{
            WorthQueryDesktopTemporalHomeBinding, WorthQueryTemporalCatchUpStatus,
        },
        MonotonicDeadline, RecoveryProgression, SessionScheduleDenial, SessionScheduleWake,
        WorthQueryCommitWatchDenial,
    },
    InstallableProgram, Session,
};

type WakeProbe<P> =
    Box<dyn FnMut(&Session<'_, P>) -> Result<Option<Instant>, DaemonPumpError> + Send>;
type Maintenance<P> = Box<dyn FnMut(&Session<'_, P>) -> Result<(), DaemonPumpError> + Send>;

/// Installed schedule and observation sources served by one leased daemon pump.
pub struct DaemonPumpPolicy<P: InstallableProgram> {
    pub(super) work_timeout: Duration,
    pub(super) wake_probes: Vec<WakeProbe<P>>,
    pub(super) aftermath: Option<Maintenance<P>>,
    pub(super) staging_gc: Option<Maintenance<P>>,
}

impl<P: InstallableProgram> DaemonPumpPolicy<P> {
    pub fn new(work_timeout: Duration) -> Self {
        Self {
            work_timeout,
            wake_probes: Vec::new(),
            aftermath: None,
            staging_gc: None,
        }
    }

    /// Drive the installed conditional clock. `clock_origin` is the runtime
    /// instant that corresponds to logical tick zero on its external timeline.
    /// The advance callback supplies the catch-up coordinate and budget.
    pub fn schedule<Binding>(
        mut self,
        clock_origin: Instant,
        mut advance: impl FnMut(&Session<'_, P>) -> Result<WorthQueryTemporalCatchUpStatus, SessionScheduleDenial>
            + Send
            + 'static,
    ) -> Self
    where
        Binding: WorthQueryApplicationConditionalBinding<P::Schema>,
        Binding::Installed: WorthQueryDesktopTemporalHomeBinding<P::Schema>,
    {
        self.wake_probes.push(Box::new(move |session| {
            let next_wake = || {
                session
                    .schedule()
                    .next_wake_for::<Binding>()
                    .map_err(DaemonPumpError::Schedule)
            };
            let wake = next_wake()?;
            let deadline = schedule_timer(wake.as_ref(), clock_origin)?;
            if deadline.is_some_and(|due| due <= Instant::now()) {
                let status = advance(session).map_err(DaemonPumpError::Schedule)?;
                let upcoming = next_wake()?;
                match status {
                    WorthQueryTemporalCatchUpStatus::CaughtUp
                        if same_wake(wake.as_ref(), upcoming.as_ref()) =>
                    {
                        return Err(DaemonPumpError::UnsettledWake);
                    }
                    WorthQueryTemporalCatchUpStatus::CaughtUp
                    | WorthQueryTemporalCatchUpStatus::StepLimitReached => {}
                    status => return Err(DaemonPumpError::TemporalStopped(status)),
                }
                return schedule_timer(upcoming.as_ref(), clock_origin);
            }
            Ok(deadline)
        }));
        self
    }

    /// Maintain the expiry of a configured observation channel key.
    pub fn observed<C>(mut self, key: C::Key) -> Self
    where
        C: WorthObservedChannel<P::Schema> + 'static,
        C::Key: Send + 'static,
    {
        self.wake_probes.push(Box::new(move |session| {
            let observations = session.observed();
            let mut deadline = observations
                .next_deadline::<C>(key.clone())
                .map_err(DaemonPumpError::Observed)?;
            if deadline.as_ref().is_some_and(MonotonicDeadline::is_elapsed) {
                observations
                    .read::<C>(key.clone())
                    .map_err(DaemonPumpError::Observed)?;
                deadline = observations
                    .next_deadline::<C>(key.clone())
                    .map_err(DaemonPumpError::Observed)?;
            }
            timer_wake(deadline.as_ref())
        }));
        self
    }

    /// Dispatch retained recovery custody under a fresh Query recovery phase.
    pub fn aftermath(
        mut self,
        per_wake: NonZeroUsize,
        mut dispatch: impl FnMut(RecoveryProgression<'_>) -> Result<DaemonAftermathDispatch, DaemonPumpError>
            + Send
            + 'static,
    ) -> Self {
        self.aftermath = Some(Box::new(move |session| {
            let recovery = session.recovery();
            for _ in 0..per_wake.get() {
                let step = recovery
                    .advance((), |phase, ()| dispatch(phase))
                    .map_err(|(_, denial)| DaemonPumpError::Recovery(denial))??;
                if matches!(step, DaemonAftermathDispatch::Idle) {
                    break;
                }
            }
            Ok(())
        }));
        self
    }

    /// Call an application-owned staging cleanup hook on pump wakes.
    pub fn staging_gc(
        mut self,
        sweep: impl FnMut(&Session<'_, P>) -> Result<(), DaemonPumpError> + Send + 'static,
    ) -> Self {
        self.staging_gc = Some(Box::new(sweep));
        self
    }
}

fn schedule_timer<Clock>(
    wake: Option<&SessionScheduleWake<Clock>>,
    origin: Instant,
) -> Result<Option<Instant>, DaemonPumpError> {
    match wake {
        Some(SessionScheduleWake::Logical(tick)) => origin
            .checked_add(Duration::from_nanos(tick.nanoseconds()))
            .map(Some)
            .ok_or(DaemonPumpError::InvalidDeadline),
        Some(SessionScheduleWake::Timer(deadline)) => timer_wake(Some(deadline)),
        None => Ok(None),
    }
}

fn same_wake<Clock>(
    previous: Option<&SessionScheduleWake<Clock>>,
    next: Option<&SessionScheduleWake<Clock>>,
) -> bool {
    match (previous, next) {
        (Some(SessionScheduleWake::Timer(left)), Some(SessionScheduleWake::Timer(right))) => {
            left == right
        }
        (Some(SessionScheduleWake::Logical(left)), Some(SessionScheduleWake::Logical(right))) => {
            left.nanoseconds() == right.nanoseconds()
        }
        _ => false,
    }
}

fn timer_wake(deadline: Option<&MonotonicDeadline>) -> Result<Option<Instant>, DaemonPumpError> {
    let now = Instant::now();
    deadline
        .map(|deadline| {
            now.checked_add(deadline.remaining())
                .ok_or(DaemonPumpError::InvalidDeadline)
        })
        .transpose()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DaemonAftermathDispatch {
    Processed,
    Idle,
}

#[derive(Debug)]
pub enum DaemonPumpError {
    InvalidDeadline,
    HomeClosed,
    Watch(WorthQueryCommitWatchDenial),
    Schedule(SessionScheduleDenial),
    TemporalStopped(WorthQueryTemporalCatchUpStatus),
    UnsettledWake,
    Observed(ObservedDenial),
    Recovery(worth_query_host::facade::application_contribution::WorthQueryAdvancementDenial),
    Worker(worth_http::facade::HttpWorkerAdmissionError),
    WorkerStopped,
}
