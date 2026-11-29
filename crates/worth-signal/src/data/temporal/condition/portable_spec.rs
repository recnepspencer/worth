use worth_foundational::time::{IntervalAnchor as PortableAnchor, TemporalConditionSpec};

use super::{
    ClockTick, IntervalAnchor, IntervalCondition, MissedTickPolicy, SignalError, TemporalCondition, ThrottleCondition,
};

impl TryFrom<TemporalConditionSpec> for TemporalCondition {
    type Error = SignalError;

    fn try_from(spec: TemporalConditionSpec) -> Result<Self, Self::Error> {
        use TemporalConditionSpec as Spec;
        match spec {
            Spec::AfterNanoseconds(delay) => Self::after(delay),
            Spec::AtOrAfterNanoseconds(tick) | Spec::AtOrAfterUnixNanoseconds(tick) => {
                Ok(Self::at_or_after(ClockTick::new(tick)))
            }
            Spec::DebounceNanoseconds(quiet_period) => Self::debounce(quiet_period),
            Spec::ThrottleNanoseconds(window) => Self::throttle(window),
            Spec::ThrottleLeadingNanoseconds(window) => {
                Ok(Self::Throttle(ThrottleCondition::try_new(window)?.with_leading_edge()))
            }
            Spec::StaleAfterNanoseconds(age) => Self::stale_after(age),
            Spec::IntervalNanoseconds(period) => Self::try_from(Spec::interval(
                period,
                PortableAnchor::Registration,
                MissedTickPolicy::CatchUpAll,
            )),
            Spec::Interval {
                period,
                anchor,
                missed_tick,
            } => {
                let anchor = match anchor {
                    PortableAnchor::Registration => IntervalAnchor::Registration,
                    PortableAnchor::FirstEvaluation => IntervalAnchor::FirstEvaluation,
                    PortableAnchor::ExplicitTick(tick) => {
                        IntervalAnchor::ExplicitTick(ClockTick::new(tick))
                    }
                };
                let interval = IntervalCondition::try_new(period)?
                    .with_anchor(anchor)
                    .with_missed_tick_policy(missed_tick);
                Ok(Self::interval(interval))
            }
            Spec::SnapshotAdvance => Err(SignalError::invalid_input(
                "snapshot advancement cannot schedule a named clock wake",
            )),
        }
    }
}
