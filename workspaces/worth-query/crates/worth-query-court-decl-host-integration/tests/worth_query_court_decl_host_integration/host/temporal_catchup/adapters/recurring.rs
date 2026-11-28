//! Adapts the Reminder fixture to the Host recurring occurrence author.
use super::*;

pub(super) fn next_reminder_occurrence(
    input: &FireReminderInput,
    schedule: &primary_graph::WorthQueryTemporalOccurrenceSchedule,
    next_revision: u64,
) -> Result<
    WorthQueryTemporalOccurrenceOutcome<FireReminderInput>,
    primary_graph::WorthQueryTemporalInvocationFailure,
> {
    use worth_query_host::facade::temporal_contribution::{
        recurring_next_occurrence_with_schedule, WorthQueryRecurringOccurrence,
    };
    let fired = WorthQueryRecurringOccurrence {
        rule_id: input.identity.clone(),
        due_ns: input.due,
        revision: input.revision,
        interval_ns: input.interval,
        max_fires: input.max_fires,
        fired_count: input.fired_count,
    };
    match recurring_next_occurrence_with_schedule(&fired, schedule, next_revision)? {
        WorthQueryTemporalOccurrenceOutcome::Complete => {
            Ok(WorthQueryTemporalOccurrenceOutcome::Complete)
        }
        WorthQueryTemporalOccurrenceOutcome::Reschedule {
            next_due_nanoseconds,
            next_input,
            next_input_identity,
            next_idempotency,
        } => Ok(WorthQueryTemporalOccurrenceOutcome::Reschedule {
            next_due_nanoseconds,
            next_input: FireReminderInput {
                identity: next_input.rule_id,
                revision: next_input.revision,
                due: next_input.due_ns,
                interval: next_input.interval_ns,
                max_fires: next_input.max_fires,
                fired_count: next_input.fired_count,
            },
            next_input_identity,
            next_idempotency,
        }),
    }
}
