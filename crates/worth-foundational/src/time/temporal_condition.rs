//! Portable temporal intent in the application's named clock coordinates.

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum TemporalConditionSpec {
    AfterNanoseconds(u64),
    AtOrAfterUnixNanoseconds(u64),
    DebounceNanoseconds(u64),
    ThrottleNanoseconds(u64),
    ThrottleLeadingNanoseconds(u64),
    StaleAfterNanoseconds(u64),
    /// Original archive form with registration anchoring and full catch-up.
    IntervalNanoseconds(u64),
    SnapshotAdvance,
    AtOrAfterNanoseconds(u64),
    Interval {
        period: u64,
        anchor: IntervalAnchor,
        missed_tick: MissedTickPolicy,
    },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum IntervalAnchor {
    Registration,
    FirstEvaluation,
    ExplicitTick(u64),
}

#[derive(
    Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize,
)]
pub enum MissedTickPolicy {
    CollapseToOne,
    CatchUpAll,
    SkipToLatest,
}

impl TemporalConditionSpec {
    pub const fn after(delay: u64) -> Self {
        Self::AfterNanoseconds(delay)
    }

    pub const fn at_or_after(coordinate: u64) -> Self {
        Self::AtOrAfterNanoseconds(coordinate)
    }

    pub const fn debounce(quiet_period: u64) -> Self {
        Self::DebounceNanoseconds(quiet_period)
    }

    pub const fn throttle(window: u64) -> Self {
        Self::ThrottleNanoseconds(window)
    }

    /// Admit the first event immediately and suppress subsequent events within the window.
    pub const fn throttle_leading(window: u64) -> Self {
        Self::ThrottleLeadingNanoseconds(window)
    }

    pub const fn stale_after(age: u64) -> Self {
        Self::StaleAfterNanoseconds(age)
    }

    pub const fn interval(
        period: u64,
        anchor: IntervalAnchor,
        missed_tick: MissedTickPolicy,
    ) -> Self {
        Self::Interval {
            period,
            anchor,
            missed_tick,
        }
    }

    pub const fn duration_is_valid(self) -> bool {
        match self {
            Self::AfterNanoseconds(value)
            | Self::DebounceNanoseconds(value)
            | Self::ThrottleNanoseconds(value)
            | Self::ThrottleLeadingNanoseconds(value)
            | Self::StaleAfterNanoseconds(value)
            | Self::IntervalNanoseconds(value)
            | Self::Interval { period: value, .. } => value > 0,
            Self::AtOrAfterNanoseconds(_)
            | Self::AtOrAfterUnixNanoseconds(_)
            | Self::SnapshotAdvance => true,
        }
    }
}
