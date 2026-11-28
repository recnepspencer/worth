pub use worth_foundational::time::{IntervalAnchor, MissedTickPolicy, TemporalConditionSpec};
pub use TemporalConditionSpec as WorthQueryTemporalCondition;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum WorthQueryTemporalWake {
    MonotonicClock,
    WallClock,
    OnSnapshotAdvance,
}

pub(crate) fn temporal_condition_token(condition: WorthQueryTemporalCondition) -> String {
    match condition {
        WorthQueryTemporalCondition::AfterNanoseconds(value) => format!("after-ns:{value}"),
        WorthQueryTemporalCondition::AtOrAfterUnixNanoseconds(value) => {
            format!("at-or-after-unix-ns:{value}")
        }
        WorthQueryTemporalCondition::DebounceNanoseconds(value) => format!("debounce-ns:{value}"),
        WorthQueryTemporalCondition::ThrottleNanoseconds(value) => format!("throttle-ns:{value}"),
        WorthQueryTemporalCondition::StaleAfterNanoseconds(value) => {
            format!("stale-after-ns:{value}")
        }
        WorthQueryTemporalCondition::IntervalNanoseconds(value) => format!("interval-ns:{value}"),
        WorthQueryTemporalCondition::AtOrAfterNanoseconds(value) => {
            format!("at-or-after-ns:{value}")
        }
        WorthQueryTemporalCondition::Interval {
            period,
            anchor,
            missed_tick,
        } => {
            let (anchor, missed_tick) = interval_policy_tokens(anchor, missed_tick);
            format!("interval-v1:{period}:{anchor}:{missed_tick}")
        }
        WorthQueryTemporalCondition::SnapshotAdvance => "snapshot-advance".to_string(),
    }
}

pub(crate) fn temporal_wake_token(wake: WorthQueryTemporalWake) -> &'static str {
    match wake {
        WorthQueryTemporalWake::MonotonicClock => "monotonic-clock",
        WorthQueryTemporalWake::WallClock => "wall-clock",
        WorthQueryTemporalWake::OnSnapshotAdvance => "snapshot-advance",
    }
}

pub(crate) fn interval_policy_tokens(
    anchor: IntervalAnchor,
    missed_tick: MissedTickPolicy,
) -> (String, &'static str) {
    let anchor = match anchor {
        IntervalAnchor::Registration => "registration".to_owned(),
        IntervalAnchor::FirstEvaluation => "first-evaluation".to_owned(),
        IntervalAnchor::ExplicitTick(tick) => format!("explicit-ns:{tick}"),
    };
    let policy = match missed_tick {
        MissedTickPolicy::CollapseToOne => "collapse-to-one",
        MissedTickPolicy::CatchUpAll => "catch-up-all",
        MissedTickPolicy::SkipToLatest => "skip-to-latest",
    };
    (anchor, policy)
}
