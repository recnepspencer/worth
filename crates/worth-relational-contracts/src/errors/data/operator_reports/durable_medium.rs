//! Report a durable medium's publication stop by what its publisher can do.
use super::*;
use crate::durability::medium::publication_failure::{
    RelationalDurableMediumFailure, RelationalDurableMediumStop as Stop,
};
use crate::durability::medium::unresolved::RelationalDurabilityUnresolved;
use worth_execution::report::RetryHint;
use DenialClass::*;
use Disposition::*;

report!(RelationalDurableMediumFailure, failure => {
    match failure.stop() {
        Stop::EntryTooLarge { .. } => (
            Exhausted,
            CorrectInput,
            "relational.durable_medium.entry_too_large",
            "The publication is larger than the durable medium admits.",
        ),
        Stop::CapacityExhausted => (
            Exhausted,
            Retry(RetryHint::AfterBackoff),
            "relational.durable_medium.capacity",
            "The durable medium has no room for the publication now.",
        ),
        Stop::Busy => (
            Unavailable,
            Retry(RetryHint::AfterBackoff),
            "relational.durable_medium.busy",
            "Another publication holds the durable medium.",
        ),
        Stop::Request(cause) => (
            cause.denial_class(),
            cause.disposition(),
            "relational.durable_medium.request",
            "The publishing request stopped before the durable medium.",
        ),
        Stop::DeadlineElapsed => (
            DeadlineElapsed,
            Final,
            "relational.durable_medium.deadline",
            "The durable publication deadline elapsed.",
        ),
        Stop::Unavailable => (
            Unavailable,
            Escalate,
            "relational.durable_medium.unavailable",
            "The durable medium does not admit publications.",
        ),
        Stop::PositionConflict => (
            Conflict,
            Escalate,
            "relational.durable_medium.position_conflict",
            "The durable medium did not admit the publication's position.",
        ),
        Stop::Storage => (
            ExternalEffect,
            Escalate,
            "relational.durable_medium.storage",
            "The durable medium's storage did not complete the publication.",
        ),
    }
});

impl fmt::Display for RelationalDurableMediumFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.stop() {
            Stop::EntryTooLarge {
                entry_bytes,
                maximum_bytes,
            } => write!(
                formatter,
                "The publication holds {entry_bytes} bytes. The durable medium admits at most {maximum_bytes} bytes in one publication. Use smaller independent seed batches if the import allows separate commits."
            ),
            _ => formatter.write_str(self.diagnostic_summary().trim_end_matches('.')),
        }
    }
}

impl Error for RelationalDurableMediumFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause()
    }
}

display_error!(RelationalDurabilityUnresolved, error => &error.detail(); error => Some(error.failure()));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_publication_explains_limit_and_smaller_seed_batches() {
        let refusal = RelationalDurableMediumFailure::new(Stop::EntryTooLarge {
            entry_bytes: 8_192,
            maximum_bytes: 4_096,
        });

        assert_eq!(refusal.denial_class(), Exhausted);
        assert_eq!(refusal.disposition(), CorrectInput);
        let explanation = refusal.explanation();
        assert!(explanation.contains("holds 8192 bytes"));
        assert!(explanation.contains("at most 4096 bytes in one publication"));
        assert!(explanation.contains("smaller independent seed batches"));
    }
}
