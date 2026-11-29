use worth_runtime_bridge::facade::{
    BridgeManagedClockObservationOutcome, BridgeManagedTemporalDenialKind,
};

use super::{ErasedClockObservationOutcome, ErasedClockObservationReceipt};

pub(super) fn map_bridge_clock_outcome(
    outcome: Result<
        BridgeManagedClockObservationOutcome,
        worth_runtime_bridge::facade::BridgeManagedTemporalDenial,
    >,
    retain: impl FnOnce(
        worth_runtime_bridge::facade::BridgeManagedClockAcceptedObservation,
    ) -> ErasedClockObservationReceipt,
) -> ErasedClockObservationOutcome {
    match outcome {
        Ok(BridgeManagedClockObservationOutcome::Accepted(accepted)) => {
            ErasedClockObservationOutcome::Accepted(retain(accepted))
        }
        Ok(BridgeManagedClockObservationOutcome::Duplicate(duplicate)) => {
            ErasedClockObservationOutcome::Duplicate(retain(duplicate))
        }
        Ok(BridgeManagedClockObservationOutcome::Stale) => ErasedClockObservationOutcome::Stale,
        Ok(BridgeManagedClockObservationOutcome::Reordered) => {
            ErasedClockObservationOutcome::Reordered
        }
        Err(denial) => map_bridge_denial(denial.kind(), denial.detail().to_string()),
    }
}

fn map_bridge_denial(
    kind: BridgeManagedTemporalDenialKind,
    detail: String,
) -> ErasedClockObservationOutcome {
    match kind {
        BridgeManagedTemporalDenialKind::ClosedClockBinding => {
            ErasedClockObservationOutcome::Closed
        }
        kind => ErasedClockObservationOutcome::Failed {
            kind: super::WorthQueryConditionalClockObservationFailureKind::Bridge(kind),
            detail,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_denials_preserve_the_exact_failure_kind() {
        for expected in [
            BridgeManagedTemporalDenialKind::RetentionCapacityExhausted,
            BridgeManagedTemporalDenialKind::ForeignClockTimeline,
            BridgeManagedTemporalDenialKind::SignalTemporalFailure,
        ] {
            assert!(matches!(
                map_bridge_denial(expected, "native clock refusal".into()),
                ErasedClockObservationOutcome::Failed {
                    kind: super::super::WorthQueryConditionalClockObservationFailureKind::Bridge(actual),
                    ..
                } if actual == expected
            ));
        }
        assert!(matches!(
            map_bridge_denial(
                BridgeManagedTemporalDenialKind::ClosedClockBinding,
                "closed".to_string(),
            ),
            ErasedClockObservationOutcome::Closed
        ));
    }
}
