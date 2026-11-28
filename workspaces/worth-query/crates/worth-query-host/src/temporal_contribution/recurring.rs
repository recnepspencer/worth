//! Stock recurring desktop rule: the canonical occurrence input, its
//! projection from a rule row and occurrence advancement. The application
//! binds these to its schema and owns the rule row.

use std::marker::PhantomData;
use worth_query_declaration::facade::application_schema::StringApplicationValueBinding;
use worth_query_execution::facade::primary_graph::{
    WorthQueryInvariantMutationTarget, WorthQueryTemporalInvocationFailure,
    WorthQueryTemporalInvocationFailureKind, WorthQueryTemporalOccurrenceOutcome,
};
use worth_query_installation::facade::{
    WorthQueryClockCoordinate, WorthQueryConditionalNodeLocation, WorthQueryConditionalNodeRef,
    WorthQueryNamedClock, WorthQueryTemporalIntentCandidate,
    WorthQueryTemporalIntentIdempotencyRelation, WorthQueryTemporalIntentIdentity,
    WorthQueryTemporalIntentProjectionFailure, WorthQueryTemporalIntentProjectionFailureKind,
    WorthQueryTemporalIntentProjector, WorthQueryTemporalOperationInputIdentity,
};

use worth_query_declaration::facade::application_schema::WorthQueryRecurringLifecycle;

/// One due occurrence of a recurring rule; the input of its fire operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryRecurringOccurrence {
    pub rule_id: String,
    pub revision: u64,
    pub due_ns: u64,
    pub interval_ns: u64,
    pub max_fires: u64,
    pub fired_count: u64,
}
worth_query_declaration::worth_query_portable_type!(
    WorthQueryRecurringOccurrence => "worth.recurring.occurrence.v1"
);
worth_query_declaration::worth_query_structured_value_binding!(
    pub WorthQueryRecurringOccurrenceBinding for WorthQueryRecurringOccurrence {
        identity: "worth.recurring.occurrence.v1"
    }
);

/// A recurring rule's reconstruction row: the occurrence it schedules and its
/// lifecycle.
pub trait WorthQueryRecurringRow {
    fn occurrence(&self) -> WorthQueryRecurringOccurrence;
    fn lifecycle(&self) -> WorthQueryRecurringLifecycle;
}

/// Stable semantic identities of one recurring rule's installed parts.
pub trait WorthQueryRecurringRuleIdentity: 'static {
    const NODE: &'static str;
    const CLOCK: &'static str;
    const PROJECTOR: &'static str;
    const INVOKER: &'static str;
    const PRINCIPAL_SOURCE: &'static str;
    const INTERVAL_ANCHOR: worth_foundational::time::IntervalAnchor =
        worth_foundational::time::IntervalAnchor::Registration;
    const MISSED_TICK_POLICY: worth_foundational::time::MissedTickPolicy =
        worth_foundational::time::MissedTickPolicy::CatchUpAll;
}

/// Conditional node marker of recurring rule `Rule`.
pub struct WorthQueryRecurringNode<Rule>(PhantomData<fn() -> Rule>);

impl<Rule: WorthQueryRecurringRuleIdentity> WorthQueryRecurringNode<Rule> {
    /// The rule's operation conditional node, located by [`WorthQueryRecurringRuleIdentity::NODE`].
    ///
    /// # Panics
    ///
    /// Panics when `Rule::NODE` is not a valid conditional-node identity.
    pub fn reference() -> WorthQueryConditionalNodeRef<Rule, Rule, Rule, Self> {
        WorthQueryConditionalNodeRef::from_declared_location(
            WorthQueryConditionalNodeLocation::operation(Rule::NODE)
                .expect("a recurring rule declares a valid conditional-node identity"),
        )
    }
}

/// Caller-pumped named clock of recurring rule `Rule`.
pub struct WorthQueryRecurringClock<Rule>(PhantomData<fn() -> Rule>);

impl<Rule> std::fmt::Debug for WorthQueryRecurringClock<Rule> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("WorthQueryRecurringClock")
    }
}

impl<Rule: WorthQueryRecurringRuleIdentity> WorthQueryNamedClock
    for WorthQueryRecurringClock<Rule>
{
    const PORTABLE_IDENTITY: &'static str = Rule::CLOCK;
}

/// Projects a rule row into its timed intent: `Active` rows schedule their
/// due occurrence, `Completed` rows retire, and `Cancelled` or `Hub` rows cancel.
pub struct WorthQueryRecurringProjector<Rule>(PhantomData<fn() -> Rule>);

impl<Rule> Default for WorthQueryRecurringProjector<Rule> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<Rule, Node, Clock, Row>
    WorthQueryTemporalIntentProjector<Node, Clock, Row, WorthQueryRecurringOccurrence>
    for WorthQueryRecurringProjector<Rule>
where
    Rule: WorthQueryRecurringRuleIdentity,
    Row: WorthQueryRecurringRow,
{
    const SEMANTIC_IDENTITY: &'static str = Rule::PROJECTOR;

    fn project(
        &self,
        row: &Row,
    ) -> Result<
        WorthQueryTemporalIntentCandidate<Clock, WorthQueryRecurringOccurrence>,
        WorthQueryTemporalIntentProjectionFailure,
    > {
        let invalid = |detail: String| {
            WorthQueryTemporalIntentProjectionFailure::new(
                WorthQueryTemporalIntentProjectionFailureKind::InvalidIdentity,
                detail,
            )
        };
        let occurrence = row.occurrence();
        let identity = WorthQueryTemporalIntentIdentity::declare(occurrence.rule_id.clone())
            .map_err(|denial| invalid(denial.to_string()))?;
        let (input_identity, idempotency) = occurrence_identities(&occurrence).map_err(invalid)?;
        let due = WorthQueryClockCoordinate::from_nanoseconds(occurrence.due_ns);
        let candidate = match row.lifecycle() {
            WorthQueryRecurringLifecycle::Active => {
                WorthQueryTemporalIntentCandidate::active::<StringApplicationValueBinding>
            }
            WorthQueryRecurringLifecycle::Completed => {
                WorthQueryTemporalIntentCandidate::completed::<StringApplicationValueBinding>
            }
            WorthQueryRecurringLifecycle::Cancelled | WorthQueryRecurringLifecycle::Hub => {
                WorthQueryTemporalIntentCandidate::cancelled::<StringApplicationValueBinding>
            }
        };
        let (record, revision) = (occurrence.rule_id.clone(), occurrence.revision);
        let interval = occurrence.interval_ns;
        let candidate = candidate(
            identity,
            record,
            revision,
            due,
            occurrence,
            input_identity,
            idempotency,
        )
        .map_err(|_| invalid("recurring rule identity does not encode".to_owned()))?;
        if interval == 0 {
            return Ok(candidate);
        }
        Ok(candidate.with_temporal_condition(
            worth_foundational::time::TemporalConditionSpec::interval(
                interval,
                Rule::INTERVAL_ANCHOR,
                Rule::MISSED_TICK_POLICY,
            ),
        ))
    }
}

/// Invoker identity for the application's recurring rule.
pub struct WorthQueryRecurringInvoker<Rule>(PhantomData<fn() -> Rule>);

impl<Rule> Default for WorthQueryRecurringInvoker<Rule> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

/// Decision of a recurring rule's schedule action: the hub scoping every
/// rule and, for a rule that already exists, its target and next revision.
pub struct WorthQueryRecurringScheduleDecision<Schema, Entity> {
    pub hub: WorthQueryInvariantMutationTarget<Schema, Entity>,
    pub existing: Option<(WorthQueryInvariantMutationTarget<Schema, Entity>, u64)>,
}

#[doc(hidden)]
pub fn recurring_invocation_failure(
    kind: WorthQueryTemporalInvocationFailureKind,
    cause: impl std::fmt::Debug,
) -> WorthQueryTemporalInvocationFailure {
    WorthQueryTemporalInvocationFailure::new(kind, format!("{cause:?}"))
}

/// Decides what follows the occurrence firing now: completion after
/// `max_fires` fires (or for a zero interval), otherwise the next occurrence
/// one interval later under `next_revision`.
pub fn recurring_next_occurrence(
    fired: &WorthQueryRecurringOccurrence,
    current_due_ns: u64,
    next_revision: u64,
) -> Result<
    WorthQueryTemporalOccurrenceOutcome<WorthQueryRecurringOccurrence>,
    WorthQueryTemporalInvocationFailure,
> {
    let fired_count = fired.fired_count.saturating_add(1);
    if fired_count >= fired.max_fires || fired.interval_ns == 0 {
        return Ok(WorthQueryTemporalOccurrenceOutcome::Complete);
    }
    let rejected = |detail: String| {
        WorthQueryTemporalInvocationFailure::new(
            WorthQueryTemporalInvocationFailureKind::InvocationRejected,
            detail,
        )
    };
    use worth_foundational::time::{IntervalAnchor, MissedTickPolicy, TemporalConditionSpec};
    let condition = worth_runtime_bridge::facade::BridgeTemporalCondition::from_spec(
        TemporalConditionSpec::interval(
            fired.interval_ns,
            IntervalAnchor::Registration,
            MissedTickPolicy::CatchUpAll,
        ),
    )
    .map_err(|denial| rejected(denial.detail().to_owned()))?;
    let due_ns = condition
        .interval_successor(current_due_ns, current_due_ns)
        .map_err(|denial| rejected(denial.detail().to_owned()))?
        .expect("recurring rule uses an interval");
    reschedule_occurrence(fired, next_revision, fired_count, due_ns)
}

/// Authors the next rule-row input using the installed Signal interval policy.
pub fn recurring_next_occurrence_with_schedule(
    fired: &WorthQueryRecurringOccurrence,
    schedule: &worth_query_execution::facade::primary_graph::WorthQueryTemporalOccurrenceSchedule,
    next_revision: u64,
) -> Result<
    WorthQueryTemporalOccurrenceOutcome<WorthQueryRecurringOccurrence>,
    WorthQueryTemporalInvocationFailure,
> {
    let fired_count = fired.fired_count.saturating_add(1);
    if fired_count >= fired.max_fires || fired.interval_ns == 0 {
        return Ok(WorthQueryTemporalOccurrenceOutcome::Complete);
    }
    let due_ns = schedule.interval_successor()?.ok_or_else(|| {
        recurring_invocation_failure(
            WorthQueryTemporalInvocationFailureKind::InvocationRejected,
            "recurring rule requires an installed interval",
        )
    })?;
    reschedule_occurrence(fired, next_revision, fired_count, due_ns)
}

fn reschedule_occurrence(
    fired: &WorthQueryRecurringOccurrence,
    next_revision: u64,
    fired_count: u64,
    due_ns: u64,
) -> Result<
    WorthQueryTemporalOccurrenceOutcome<WorthQueryRecurringOccurrence>,
    WorthQueryTemporalInvocationFailure,
> {
    let next_input = WorthQueryRecurringOccurrence {
        revision: next_revision,
        due_ns,
        fired_count,
        ..fired.clone()
    };
    let (next_input_identity, next_idempotency) =
        occurrence_identities(&next_input).map_err(|detail| {
            WorthQueryTemporalInvocationFailure::new(
                WorthQueryTemporalInvocationFailureKind::InvocationRejected,
                detail,
            )
        })?;
    Ok(WorthQueryTemporalOccurrenceOutcome::Reschedule {
        next_due_nanoseconds: due_ns,
        next_input,
        next_input_identity,
        next_idempotency,
    })
}

fn occurrence_identities(
    occurrence: &WorthQueryRecurringOccurrence,
) -> Result<
    (
        WorthQueryTemporalOperationInputIdentity,
        WorthQueryTemporalIntentIdempotencyRelation,
    ),
    String,
> {
    let key = (&occurrence.rule_id, occurrence.revision, occurrence.due_ns);
    let input =
        WorthQueryTemporalOperationInputIdentity::declare(format!("{}:{}:{}", key.0, key.1, key.2))
            .map_err(|denial| denial.to_string())?;
    let idempotency = WorthQueryTemporalIntentIdempotencyRelation::declare(&key)
        .map_err(|denial| format!("{denial:?}"))?;
    Ok((input, idempotency))
}
