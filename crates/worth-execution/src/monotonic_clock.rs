use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use worth_foundational::time::{
    BootEpoch, ClockSourceIdentity, MonotonicElapsedError, MonotonicInstant, TimeUnavailable,
};

use crate::time::{
    next_boot, system_deadline_origin, system_time_sampler, RawClockAdapter, TimeSampler,
};

mod deadline_wakes;
use deadline_wakes::ControlledDeadlineWakes;
pub use deadline_wakes::{ControlledDeadlineRegistration, ControlledDeadlineRegistrationDenial};

/// Observe-only clock. OS instants are a projection for callers of the
/// request API; deadlines retain the original boot-local coordinate.
#[derive(Clone)]
pub struct MonotonicClock {
    sampler: Arc<TimeSampler>,
    anchor: MonotonicInstant,
    origin: Instant,
    controlled_deadlines: Option<Arc<ControlledDeadlineWakes>>,
}

impl std::fmt::Debug for MonotonicClock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MonotonicClock").finish_non_exhaustive()
    }
}

impl MonotonicClock {
    pub fn system() -> Self {
        static CLOCK: OnceLock<MonotonicClock> = OnceLock::new();
        CLOCK
            .get_or_init(|| {
                let (origin, anchor) = system_deadline_origin();
                Self {
                    sampler: system_time_sampler().clone(),
                    anchor,
                    origin,
                    controlled_deadlines: None,
                }
            })
            .clone()
    }

    pub fn from_sampler(sampler: Arc<TimeSampler>) -> Self {
        let system = Self::system();
        if Arc::ptr_eq(&sampler, &system.sampler) {
            return system;
        }
        let (origin, anchor) = sampler.deadline_projection(|| system.now());
        Self {
            sampler,
            anchor,
            origin,
            controlled_deadlines: None,
        }
    }

    pub fn sampler(&self) -> &Arc<TimeSampler> {
        &self.sampler
    }

    /// Reads this clock's original timeline.
    ///
    /// Panics if the source has rebooted or the projected instant cannot be
    /// represented. Call `now_on_timeline` when the source may change boots.
    pub fn now(&self) -> Instant {
        self.now_on_timeline()
            .expect("monotonic clock left its projectable timeline")
    }

    /// Observe only while the sampler remains on this clock's original boot.
    pub fn now_on_timeline(&self) -> Option<Instant> {
        self.project(self.sampler.monotonic())
    }

    pub(crate) fn project(&self, reading: MonotonicInstant) -> Option<Instant> {
        match reading.checked_duration_since(self.anchor) {
            Ok(duration) => self.origin.checked_add(duration),
            Err(MonotonicElapsedError::EarlierIsLater) => self
                .origin
                .checked_sub(self.anchor.checked_duration_since(reading).ok()?),
            Err(MonotonicElapsedError::BootEpochMismatch(_)) => None,
        }
    }

    pub(crate) fn coordinate(&self, instant: Instant) -> Option<MonotonicInstant> {
        if instant >= self.origin {
            self.anchor.checked_add(instant.duration_since(self.origin))
        } else {
            self.anchor.checked_sub(self.origin.duration_since(instant))
        }
    }

    pub(crate) fn identity(&self) -> usize {
        Arc::as_ptr(&self.sampler) as usize
    }

    pub fn same_clock(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.sampler, &other.sampler)
    }
}

/// Owns a deterministic hold and advance control for an admission clock.
#[derive(Clone, Debug)]
pub struct MonotonicTimeController {
    clock: MonotonicClock,
    source: Arc<ControllableClock>,
}

struct ControllableClock {
    boot: BootEpoch,
    origin: MonotonicInstant,
    held: Mutex<Option<u64>>,
}

impl std::fmt::Debug for ControllableClock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ControllableClock").finish_non_exhaustive()
    }
}

impl ControllableClock {
    fn running_ticks(&self) -> u64 {
        let duration = system_time_sampler()
            .monotonic()
            .checked_duration_since(self.origin)
            .expect("the system sampler retains its boot epoch");
        u64::try_from(duration.as_nanos()).expect("system clock ticks fit u64")
    }
}

impl RawClockAdapter for ControllableClock {
    fn read_wall_unix_nanos(&self) -> Result<u64, TimeUnavailable> {
        Ok(system_time_sampler().wall()?.unix_nanos())
    }

    fn read_monotonic_ticks(&self) -> (u64, BootEpoch) {
        let held = self.held.lock().expect("admission clock poisoned");
        (held.unwrap_or_else(|| self.running_ticks()), self.boot)
    }

    fn source_identity(&self) -> ClockSourceIdentity {
        ClockSourceIdentity::new(0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MonotonicTimeConstructionDenial {
    IdentityExhausted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MonotonicTimeAdvanceDenial {
    NotHeld,
    InstantOverflow,
}

impl MonotonicTimeController {
    pub fn new() -> Result<Self, MonotonicTimeConstructionDenial> {
        let boot = next_boot().0;
        let source = Arc::new(ControllableClock {
            boot,
            origin: system_time_sampler().monotonic(),
            held: Mutex::new(None),
        });
        let mut clock = MonotonicClock::from_sampler(Arc::new(TimeSampler::new(source.clone())));
        clock.controlled_deadlines = Some(Arc::default());
        Ok(Self { clock, source })
    }

    pub fn clock(&self) -> MonotonicClock {
        self.clock.clone()
    }

    pub fn hold(&self) -> Instant {
        let mut held = self.source.held.lock().expect("admission clock poisoned");
        let ticks = *held.get_or_insert_with(|| self.source.running_ticks());
        self.clock
            .project(MonotonicInstant::new(ticks, self.source.boot))
            .expect("the held instant is on its original timeline")
    }

    pub fn advance(&self, elapsed: Duration) -> Result<Instant, MonotonicTimeAdvanceDenial> {
        let mut held = self.source.held.lock().expect("admission clock poisoned");
        let ticks = held.as_mut().ok_or(MonotonicTimeAdvanceDenial::NotHeld)?;
        let next = MonotonicInstant::new(*ticks, self.source.boot)
            .checked_add(elapsed)
            .ok_or(MonotonicTimeAdvanceDenial::InstantOverflow)?;
        let projected = self
            .clock
            .project(next)
            .ok_or(MonotonicTimeAdvanceDenial::InstantOverflow)?;
        *ticks += u64::try_from(elapsed.as_nanos())
            .map_err(|_| MonotonicTimeAdvanceDenial::InstantOverflow)?;
        drop(held);
        self.clock
            .controlled_deadlines
            .as_ref()
            .expect("the controller installs its deadline queue")
            .wake_due(projected);
        Ok(projected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::ControlledTime;

    #[test]
    fn a_reboot_cannot_turn_monotonic_reads_into_the_original_instant() {
        let source = Arc::new(ControlledTime::at_unix_secs(0));
        let clock = MonotonicClock::from_sampler(Arc::new(TimeSampler::new(source.clone())));
        source.advance(Duration::from_millis(10));
        source.reboot_epoch();
        assert_eq!(clock.now_on_timeline(), None);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| clock.now())).is_err());
    }
}
