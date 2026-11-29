//! Project a signed wall cutoff once onto the installed monotonic timeline.

use std::time::{Duration, Instant};

use super::WorthQueryInboundCustody;
use worth_execution::MonotonicClock;

impl WorthQueryInboundCustody {
    pub(super) fn dedupe_expiry(&self, cutoff: u64) -> Option<(Instant, u64)> {
        project_cutoff(&self.clock, cutoff).map(|deadline| (deadline, cutoff))
    }
}

fn project_cutoff(clock: &MonotonicClock, inclusive_unix_seconds: u64) -> Option<Instant> {
    let exclusive = Duration::from_secs(inclusive_unix_seconds.checked_add(1)?);
    clock.deadline_at_unix_time(exclusive)?.instant_on(clock)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use worth_execution::time::{ControlledTime, TimeSampler};

    #[test]
    fn signed_cutoff_expires_on_monotonic_time_after_wall_steps_back() {
        let source = Arc::new(ControlledTime::at_unix_secs(100));
        let clock = MonotonicClock::from_sampler(Arc::new(TimeSampler::new(source.clone())));
        let deadline = clock.deadline_at(project_cutoff(&clock, 102).unwrap());
        source.step_wall_back(Duration::from_secs(50));
        assert!(!deadline.is_elapsed());
        source.advance(Duration::from_secs(2));
        assert!(!deadline.is_elapsed());
        source.advance(Duration::from_secs(1));
        assert!(deadline.is_elapsed());
    }
}
