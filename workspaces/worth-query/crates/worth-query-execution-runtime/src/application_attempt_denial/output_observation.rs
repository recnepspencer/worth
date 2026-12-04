//! Lossless native source-output stop in a decision dependency comparison.
use super::*;
use worth_query_execution_contracts::facade::ConsumedOutputVerificationStop as Stop;
impl WorthQueryApplicationAttemptDenial {
    pub fn output_observation(stop: Stop) -> Self {
        let kind = match stop {
            Stop::ManagedIndex(cause) => {
                return Self::managed_index(cause, "source output observation")
            }
            Stop::Execution(cause) => {
                return Self::relational_read_stopped(cause, "source output observation")
            }
            Stop::SourceQueryAuthorization(kind) => {
                return Self::request_authority_lost(
                    crate::authorization_denial::WorthQueryOperationAuthorizationDenial::new(
                        kind,
                        "source query permission",
                    ),
                )
            }
            Stop::Interrupted(event) => match event.interruption() {
                worth_relational::facade::mvcc::RelationalOperationInterruption::Cancelled => {
                    WorthQueryApplicationAttemptDenialKind::Cancelled
                }
                worth_relational::facade::mvcc::RelationalOperationInterruption::TimedOut => {
                    WorthQueryApplicationAttemptDenialKind::DeadlineExceeded
                }
            },
            Stop::WorkExhausted | Stop::CapacityExhausted(_) => {
                WorthQueryApplicationAttemptDenialKind::DecisionFactBudgetExceeded
            }
            Stop::RetryCurrentness(_) => WorthQueryApplicationAttemptDenialKind::SourceChanged,
            Stop::Unavailable | Stop::PendingUpstream => {
                WorthQueryApplicationAttemptDenialKind::MissingAuthoritativeFact
            }
        };
        Self::from_cause(
            kind,
            "source output observation".to_owned(),
            AttemptDenialCause::OutputObservation(Box::new(stop)),
        )
    }
}
