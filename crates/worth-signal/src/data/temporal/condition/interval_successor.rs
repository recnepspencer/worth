use super::{ClockTick, IntervalCondition, MissedTickPolicy, SignalError};

impl IntervalCondition {
    /// Plans the next due coordinate and the number of skipped occurrences.
    /// The same calculation drives regeneration of the ready wake.
    pub fn successor_due_tick(
        &self,
        consumed_due: ClockTick,
        observed: ClockTick,
    ) -> Result<(ClockTick, u64), SignalError> {
        let period = self.period().get();
        let elapsed = observed.get().saturating_sub(consumed_due.get()) / period;
        let suppressed = match self.missed_tick_policy() {
            MissedTickPolicy::CatchUpAll => 0,
            MissedTickPolicy::SkipToLatest => elapsed.saturating_sub(1),
            MissedTickPolicy::CollapseToOne => elapsed,
        };
        let next = suppressed
            .checked_add(1)
            .and_then(|periods| periods.checked_mul(period))
            .and_then(|offset| consumed_due.get().checked_add(offset))
            .ok_or_else(|| SignalError::invalid_input("interval successor exceeds clock range"))?;
        Ok((ClockTick::new(next), suppressed))
    }
}
