use super::{
    BridgeManagedClockAcceptedObservation, BridgeManagedClockBinding,
    BridgeManagedClockObservationOutcome, BridgeManagedClockObservationParts,
    BridgeManagedTemporalDenial, BridgeManagedTemporalDenialKind,
};
use crate::conditional_execution::execution_view::BridgeConditionalExecutionView;

enum WakeTiming {
    Ready,
    Scheduled(worth_signal::facade::ClockTick),
}

/// A pending wake observed on one live Bridge clock lane.
pub struct BridgeManagedClockWake {
    timing: WakeTiming,
    lease: std::sync::Arc<super::contract::BridgeManagedClockLease>,
}

impl BridgeManagedClockWake {
    /// Ready work is immediate. A scheduled logical tick has no host timer.
    pub fn on_installed_clock(
        self,
        owner_clock: &worth_execution::MonotonicClock,
    ) -> Option<worth_execution::MonotonicDeadline> {
        if !self.lease.is_live() {
            return None;
        }
        match self.timing {
            WakeTiming::Ready => match &self.lease.sampler {
                Some(sampler) => sampler.current_deadline(),
                None => owner_clock
                    .now_on_timeline()
                    .map(|now| owner_clock.deadline_at(now)),
            },
            WakeTiming::Scheduled(tick) => self.lease.sampler.as_ref()?.deadline(tick),
        }
    }

    pub fn on_wall_clock(
        self,
        owner_clock: &worth_execution::MonotonicClock,
    ) -> Option<worth_execution::MonotonicDeadline> {
        if !self.lease.is_live() {
            return None;
        }
        match self.timing {
            WakeTiming::Ready => owner_clock
                .now_on_timeline()
                .map(|now| owner_clock.deadline_at(now)),
            WakeTiming::Scheduled(tick) => {
                owner_clock.deadline_at_unix_time(std::time::Duration::from_nanos(tick.get()))
            }
        }
    }
}

pub(super) enum ObservationAdmission {
    Advance,
    Duplicate,
    Stale,
    Reordered,
}

impl BridgeConditionalExecutionView<'_> {
    /// Return the next scheduled deadline on an installed sampled clock.
    /// Externally driven tick observations have no host monotonic deadline.
    pub fn next_wake(
        &self,
        binding: &BridgeManagedClockBinding,
    ) -> Option<worth_execution::MonotonicDeadline> {
        let (tick, lease) = self.next_scheduled_wake(binding)?;
        lease.sampler.as_ref()?.deadline(tick)
    }

    /// Inspect ready and scheduled work before projecting onto the clock timeline.
    pub fn inspect_next_wake(
        &self,
        binding: &BridgeManagedClockBinding,
    ) -> Option<BridgeManagedClockWake> {
        let cell = self.admit_managed_clock_lane(binding).ok()?;
        let lane = super::lock_lane(&cell).ok()?;
        super::lifecycle::require_clock_lane(&lane, binding).ok()?;
        let timing = if lane.signal.temporal_wake_summary().ok()?.ready_count() > 0 {
            WakeTiming::Ready
        } else {
            WakeTiming::Scheduled(lane.signal.next_wake().ok()??)
        };
        Some(BridgeManagedClockWake {
            timing,
            lease: std::sync::Arc::clone(&lane.lease),
        })
    }

    /// Scheduled coordinate on an externally driven clock's own timeline.
    pub fn next_wake_tick(
        &self,
        binding: &BridgeManagedClockBinding,
    ) -> Option<worth_signal::facade::ClockTick> {
        self.next_scheduled_wake(binding).map(|(tick, _)| tick)
    }

    fn next_scheduled_wake(
        &self,
        binding: &BridgeManagedClockBinding,
    ) -> Option<(
        worth_signal::facade::ClockTick,
        std::sync::Arc<super::contract::BridgeManagedClockLease>,
    )> {
        let cell = self.admit_managed_clock_lane(binding).ok()?;
        let lane = super::lock_lane(&cell).ok()?;
        super::lifecycle::require_clock_lane(&lane, binding).ok()?;
        Some((
            lane.signal.next_wake().ok()??,
            std::sync::Arc::clone(&lane.lease),
        ))
    }

    pub fn observe_managed_clock(
        &self,
        parts: BridgeManagedClockObservationParts<'_>,
    ) -> Result<BridgeManagedClockObservationOutcome, BridgeManagedTemporalDenial> {
        self.observe_clock(parts.binding, parts.sequence, || {
            if parts.binding.lease.sampler.is_some() {
                return Err(sampling_mode_mismatch());
            }
            validate_observation_source(&parts)?;
            Ok(parts.observed_coordinate)
        })
    }

    /// Observes the installed sampler without accepting caller-supplied time
    /// or source labels. A reboot requires closing and installing a new binding.
    pub fn observe_sampled_managed_clock(
        &self,
        binding: &BridgeManagedClockBinding,
        sequence: u64,
    ) -> Result<BridgeManagedClockObservationOutcome, BridgeManagedTemporalDenial> {
        self.observe_clock(binding, sequence, || {
            binding
                .lease
                .sampler
                .as_ref()
                .ok_or_else(sampling_mode_mismatch)?
                .coordinate()
        })
    }

    /// Event-driven lanes keep the touch cursor on a refused observation.
    pub fn managed_input_observation_stop(
        &self,
        parts: &BridgeManagedClockObservationParts<'_>,
    ) -> Result<Option<BridgeManagedClockObservationOutcome>, BridgeManagedTemporalDenial> {
        let cell = self.admit_managed_clock_lane(parts.binding)?;
        let lane = super::lock_lane(&cell)?;
        super::lifecycle::require_clock_lane(&lane, parts.binding)?;
        let stop = match classify_observation(
            lane.last_observation(),
            parts.sequence,
            parts.observed_coordinate,
        ) {
            ObservationAdmission::Stale => BridgeManagedClockObservationOutcome::Stale,
            ObservationAdmission::Reordered => BridgeManagedClockObservationOutcome::Reordered,
            _ => return Ok(None),
        };
        Ok(lane.has_event_driven_wakes().then_some(stop))
    }

    fn observe_clock(
        &self,
        binding: &BridgeManagedClockBinding,
        sequence: u64,
        observe_coordinate: impl FnOnce() -> Result<u64, BridgeManagedTemporalDenial>,
    ) -> Result<BridgeManagedClockObservationOutcome, BridgeManagedTemporalDenial> {
        let binding_identity = &binding.binding_identity;
        let cell = self.admit_managed_clock_lane(binding)?;
        // A host adapter must be called without holding a managed lane lock.
        let coordinate = observe_coordinate();
        let mut lane = super::lock_lane(&cell)?;
        super::lifecycle::require_clock_lane(&lane, binding)?;
        let observed_coordinate = coordinate?;
        let admission =
            classify_observation(lane.last_observation(), sequence, observed_coordinate);
        match admission {
            ObservationAdmission::Stale => Ok(BridgeManagedClockObservationOutcome::Stale),
            ObservationAdmission::Reordered => Ok(BridgeManagedClockObservationOutcome::Reordered),
            ObservationAdmission::Duplicate => {
                let due = lane.promote_due(binding_identity)?;
                Ok(BridgeManagedClockObservationOutcome::Duplicate(
                    BridgeManagedClockAcceptedObservation {
                        sequence,
                        observed_coordinate,
                        signal_advance_ordinal: None,
                        due,
                    },
                ))
            }
            ObservationAdmission::Advance => {
                let (signal_advance_ordinal, due) =
                    lane.advance_and_promote_due(binding_identity, observed_coordinate)?;
                lane.record_observation(sequence, observed_coordinate);
                Ok(BridgeManagedClockObservationOutcome::Accepted(
                    BridgeManagedClockAcceptedObservation {
                        sequence,
                        observed_coordinate,
                        signal_advance_ordinal: Some(signal_advance_ordinal),
                        due,
                    },
                ))
            }
        }
    }
}

pub(super) fn sampling_mode_mismatch() -> BridgeManagedTemporalDenial {
    BridgeManagedTemporalDenial::new(
        BridgeManagedTemporalDenialKind::ForeignClockSource,
        "observation must use the installed clock source",
    )
}

pub(super) fn validate_observation_source(
    parts: &BridgeManagedClockObservationParts<'_>,
) -> Result<(), BridgeManagedTemporalDenial> {
    if parts.binding.source_identity() != parts.source_identity {
        return Err(BridgeManagedTemporalDenial::new(
            BridgeManagedTemporalDenialKind::ForeignClockSource,
            "clock observation came from another installed source",
        ));
    }
    if parts.binding.timeline_identity() != parts.timeline_identity {
        return Err(BridgeManagedTemporalDenial::new(
            BridgeManagedTemporalDenialKind::ForeignClockTimeline,
            "clock observation came from another installed timeline",
        ));
    }
    Ok(())
}

pub(super) fn classify_observation(
    last: Option<(u64, u64)>,
    sequence: u64,
    coordinate: u64,
) -> ObservationAdmission {
    let Some((last_sequence, last_coordinate)) = last else {
        return ObservationAdmission::Advance;
    };
    if sequence == last_sequence && coordinate == last_coordinate {
        ObservationAdmission::Duplicate
    } else if sequence <= last_sequence {
        ObservationAdmission::Stale
    } else if coordinate < last_coordinate {
        ObservationAdmission::Reordered
    } else {
        ObservationAdmission::Advance
    }
}
