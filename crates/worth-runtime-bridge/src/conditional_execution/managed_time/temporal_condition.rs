use worth_foundational::time::TemporalConditionSpec;
use worth_signal::facade::{ClockTick, TemporalCondition};

use super::{BridgeManagedTemporalDenial, BridgeManagedTemporalDenialKind};

/// A Signal policy for a Bridge-managed clock, optionally resumed at an
/// authoritative due coordinate carried by the owning record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BridgeTemporalCondition {
    condition: TemporalCondition,
    resumed_due: Option<ClockTick>,
    leading_throttle: bool,
}

impl BridgeTemporalCondition {
    pub fn new(condition: TemporalCondition) -> Self {
        Self {
            condition,
            resumed_due: None,
            leading_throttle: false,
        }
    }

    pub fn at_or_after(due_coordinate: u64) -> Self {
        Self::new(TemporalCondition::at_or_after(ClockTick::new(
            due_coordinate,
        )))
    }

    pub fn from_spec(spec: TemporalConditionSpec) -> Result<Self, BridgeManagedTemporalDenial> {
        TemporalCondition::try_from(spec)
            .map(Self::new)
            .map_err(invalid_condition)
    }

    pub fn resuming_at(mut self, due: u64) -> Self {
        self.resumed_due = Some(ClockTick::new(due));
        self
    }

    /// Select a leading edge for a managed throttle. Ordinary throttle uses
    /// the trailing edge at the end of the fixed window.
    pub fn throttle_leading(window: u64) -> Result<Self, BridgeManagedTemporalDenial> {
        let mut schedule = Self::from_spec(TemporalConditionSpec::throttle(window))?;
        schedule.leading_throttle = true;
        Ok(schedule)
    }

    pub(super) fn throttle_on_leading_edge(&self) -> bool {
        self.leading_throttle
    }

    pub fn first_due(&self, current: u64) -> u64 {
        let current = ClockTick::new(current);
        self.resumed_due
            .unwrap_or_else(|| self.condition.first_due_tick(current))
            .get()
    }

    pub fn interval_successor(
        &self,
        due: u64,
        observed: u64,
    ) -> Result<Option<u64>, BridgeManagedTemporalDenial> {
        let TemporalCondition::Interval(interval) = &self.condition else {
            return Ok(None);
        };
        let (due, _) = interval
            .successor_due_tick(ClockTick::new(due), ClockTick::new(observed))
            .map_err(invalid_condition)?;
        Ok(Some(due.get()))
    }

    pub fn condition(&self) -> &TemporalCondition {
        &self.condition
    }

    pub fn into_condition(self) -> TemporalCondition {
        self.condition
    }
}

fn invalid_condition(cause: worth_signal::facade::SignalError) -> BridgeManagedTemporalDenial {
    BridgeManagedTemporalDenial::new(
        BridgeManagedTemporalDenialKind::InvalidContract,
        cause.to_string(),
    )
    .with_signal_cause(cause)
}
