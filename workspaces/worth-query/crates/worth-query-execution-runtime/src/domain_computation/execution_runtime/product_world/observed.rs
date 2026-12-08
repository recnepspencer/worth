//! The Home's observed input delivery borrows the installed Signal owner.
use std::time::{Duration, Instant};

use worth_execution::ExecutionRequest;
use worth_foundational::facade::EntityId;
use worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_declaration::facade::application_schema::observed::ObservedValue;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_signal::facade::{
    branch::{
        SignalBranchAdvanceDenial, SignalBranchBasisReadmissionDenial, SignalBranchMutationPort,
    },
    durability::{
        InstalledSignalObservedChannel, SignalDurableAdvanceDenial,
        SignalDurableBranchMutationPort, SignalObservedIngestRefusal, SignalObservedSample,
        SignalObservedValue,
    },
    ClockAdvanceRequest, ClockDomain, ClockTick, SignalError,
};

use super::observed_watch::{
    ObservedWatchRegistry, ObservedWatchScope, WorthQueryObservedSignalWatch,
};
use super::WorthQueryProductRuntime;

#[derive(Clone)]
pub(super) enum ObservedSignalWriter {
    Memory(SignalBranchMutationPort<(), (), (), (), ()>),
    Directory(SignalDurableBranchMutationPort<(), (), (), (), ()>),
}

#[derive(Clone)]
pub(super) struct ObservedSignal {
    writer: ObservedSignalWriter,
    origin: Instant,
    watches: ObservedWatchRegistry,
}

impl ObservedSignal {
    pub(super) fn new(clock: &WorthQueryAdmissionClock, writer: ObservedSignalWriter) -> Self {
        Self {
            writer,
            origin: clock.now(),
            watches: ObservedWatchRegistry::default(),
        }
    }

    fn sample_clock(&self, clock: &WorthQueryAdmissionClock) -> Option<ClockAdvanceRequest> {
        let elapsed = clock
            .now_on_timeline()?
            .checked_duration_since(self.origin)?;
        let millis = u64::try_from(elapsed.as_millis()).ok()?;
        Some(ClockAdvanceRequest::new(
            ClockDomain::MonotonicExecution,
            ClockTick::new(millis),
        ))
    }
}

#[derive(Debug)]
pub enum WorthQueryObservedRuntimeDenial {
    ObservedCapacityExceeded,
    ClockUnavailable,
    HeadMoved,
    Memory(SignalBranchAdvanceDenial),
    Directory(SignalDurableAdvanceDenial),
    Read(SignalBranchBasisReadmissionDenial),
    PayloadTypeMismatch,
    WatchCapacityExceeded,
    Deadline(worth_execution::ControlledDeadlineRegistrationDenial),
}

impl WorthQueryObservedRuntimeDenial {
    fn memory(cause: SignalBranchAdvanceDenial) -> Self {
        match cause {
            SignalBranchAdvanceDenial::MutationFailedNoMovement {
                error: SignalError::ObservedClockUnavailable,
            } => Self::ClockUnavailable,
            cause => Self::Memory(cause),
        }
    }

    fn directory(cause: SignalDurableAdvanceDenial) -> Self {
        match cause {
            SignalDurableAdvanceDenial::Mutation(
                SignalBranchAdvanceDenial::MutationFailedNoMovement {
                    error: SignalError::ObservedClockUnavailable,
                },
            ) => Self::ClockUnavailable,
            cause => Self::Directory(cause),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservedIngestReceipt {
    pub observed_at: Duration,
    pub next_wake: Duration,
}

/// A captured Signal sample with observations expressed in Home clock units.
pub struct WorthQueryObservedSample(SignalObservedSample);

impl WorthQueryObservedSample {
    pub fn copy_value<Value: Copy + 'static>(&self) -> Option<ObservedValue<Value>> {
        Some(match self.0.copy_value()? {
            SignalObservedValue::Fresh { value, observed_at } => ObservedValue::Fresh {
                value,
                observed_at: Duration::from_millis(observed_at.get()),
            },
            SignalObservedValue::Stale {
                last_value,
                expired_at,
            } => ObservedValue::Stale {
                last_value,
                expired_at: Duration::from_millis(expired_at.get()),
            },
            SignalObservedValue::Absent => ObservedValue::Absent,
        })
    }
}

impl WorthQueryProductRuntime {
    pub fn publish_observed<Value>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &ProductBranchObservation,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
        value: Value,
    ) -> Result<ObservedIngestReceipt, WorthQueryObservedRuntimeDenial>
    where
        Value: Copy + Eq + Send + Sync + 'static,
    {
        use WorthQueryObservedRuntimeDenial as Denial;
        let fields = self.fields();
        let basis = branch.basis().signal_basis();
        let sample_clock = || fields.observed.sample_clock(&fields.clock);
        let publication = self.while_observed_branch_current(branch, || {
            match &fields.observed.writer {
                ObservedSignalWriter::Memory(port) => port
                    .publish_observed(execution, basis, channel, key, value, &sample_clock)
                    .map_err(Denial::memory),
                ObservedSignalWriter::Directory(port) => port
                    .publish_observed(execution, basis, channel, key, value, &sample_clock)
                    .map_err(Denial::directory),
            }?
            .map_err(|SignalObservedIngestRefusal::CapacityExceeded| {
                Denial::ObservedCapacityExceeded
            })
        })??;
        if publication.changed {
            fields
                .observed
                .watches
                .notify(ObservedWatchScope::new(branch, channel, key));
        }
        Ok(ObservedIngestReceipt {
            observed_at: Duration::from_millis(publication.observed_at.get()),
            next_wake: Duration::from_millis(publication.wake.due_tick().get()),
        })
    }

    pub fn next_observed_wake(
        &self,
        branch: &ProductBranchObservation,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
    ) -> Result<Option<Duration>, WorthQueryObservedRuntimeDenial> {
        self.while_observed_branch_current(branch, || {
            self.fields()
                .signal_basis
                .observed_deadline(branch.basis().signal_basis(), channel, key)
                .map(|tick| tick.map(|tick| Duration::from_millis(tick.get())))
                .map_err(WorthQueryObservedRuntimeDenial::Read)
        })?
    }

    /// Returns the sample's scheduled wake on this Home's admission clock.
    /// An absent wake means the key has no pending expiry. A due wake stays
    /// observable until the sample is captured or a publication replaces it.
    pub fn next_observed_deadline(
        &self,
        branch: &ProductBranchObservation,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
    ) -> Result<Option<worth_execution::MonotonicDeadline>, WorthQueryObservedRuntimeDenial> {
        let wake = self.next_observed_wake(branch, channel, key)?;
        let fields = self.fields();
        wake.map(|offset| {
            let due = fields
                .observed
                .origin
                .checked_add(offset)
                .ok_or(WorthQueryObservedRuntimeDenial::ClockUnavailable)?;
            Ok(fields.clock.deadline_at(due))
        })
        .transpose()
    }

    pub fn capture_observed(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &ProductBranchObservation,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
    ) -> Result<WorthQueryObservedSample, WorthQueryObservedRuntimeDenial> {
        use WorthQueryObservedRuntimeDenial as Denial;
        let fields = self.fields();
        let basis = branch.basis().signal_basis();
        let sample_clock = || fields.observed.sample_clock(&fields.clock);
        let (sample, expired) = self.while_observed_branch_current(branch, || {
            let advance = sample_clock().ok_or(Denial::ClockUnavailable)?;
            let deadline = fields
                .signal_basis
                .observed_deadline(basis, channel, key)
                .map_err(Denial::Read)?;
            let expired = if deadline.is_some_and(|due| due <= advance.target_tick()) {
                match &fields.observed.writer {
                    ObservedSignalWriter::Memory(port) => port
                        .take_observed_wake(execution, basis, channel, key, &sample_clock)
                        .map_err(Denial::memory)?,
                    ObservedSignalWriter::Directory(port) => port
                        .take_observed_wake(execution, basis, channel, key, &sample_clock)
                        .map_err(Denial::directory)?,
                }
            } else {
                None
            };
            let sample = fields
                .signal_basis
                .capture_observed(basis, channel, key)
                .map_err(Denial::Read)?;
            Ok::<_, Denial>((sample, expired))
        })??;
        if expired.is_some() {
            fields
                .observed
                .watches
                .notify(ObservedWatchScope::new(branch, channel, key));
        }
        Ok(WorthQueryObservedSample(sample))
    }

    pub fn watch_observed(
        &self,
        branch: &ProductBranchObservation,
        channel: &InstalledSignalObservedChannel,
        key: EntityId,
    ) -> Result<WorthQueryObservedSignalWatch, WorthQueryObservedRuntimeDenial> {
        let fields = self.fields();
        self.while_observed_branch_current(branch, || {
            fields.observed.watches.open(
                ObservedWatchScope::new(branch, channel, key),
                fields.clock.clone(),
                fields.observed.origin,
            )
        })?
    }

    fn while_observed_branch_current<R>(
        &self,
        admitted: &ProductBranchObservation,
        apply: impl FnOnce() -> R,
    ) -> Result<R, WorthQueryObservedRuntimeDenial> {
        self.fields()
            .owner
            .observation_port()
            .while_product_branch_current(admitted, (), |(), _head| apply())
            .map_err(|_| WorthQueryObservedRuntimeDenial::HeadMoved)
    }
}
