//! Stock recurring desktop rule: the canonical occurrence input, its
//! projection from a rule row and occurrence advancement. The application
//! binds these to its schema and owns the rule row.

use super::recurring_vocabulary::WorthQueryRecurringRuleRefusal;
use std::marker::PhantomData;
use worth_query_declaration::facade::application_schema::StringApplicationValueBinding;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget,
    WorthQueryTemporalInvocationFailure, WorthQueryTemporalInvocationFailureKind,
    WorthQueryTemporalOccurrenceOutcome,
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
    pub fn reference(
    ) -> Result<WorthQueryConditionalNodeRef<Rule, Rule, Rule, Self>, WorthQueryRecurringNodeDenial>
    {
        let location = WorthQueryConditionalNodeLocation::operation(Rule::NODE)
            .map_err(|detail| WorthQueryRecurringNodeDenial { detail })?;
        Ok(WorthQueryConditionalNodeRef::from_declared_location(
            location,
        ))
    }
}

/// The authored recurring node identity failed the conditional-location contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryRecurringNodeDenial {
    detail: &'static str,
}

impl WorthQueryRecurringNodeDenial {
    pub fn detail(self) -> &'static str {
        self.detail
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryRecurringNodeDenial,
    "query.host.temporal.recurring_node",
    "The recurring rule declares an invalid conditional node identity.",
    match {
        Self { .. } => (InvalidInput),
    }
);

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
    pub key: WorthQueryApplicationEntityKey<Schema, Entity>,
    pub existing: Option<(WorthQueryInvariantMutationTarget<Schema, Entity>, u64)>,
}

impl<Schema, Entity> WorthQueryRecurringScheduleDecision<Schema, Entity> {
    /// Validates the entity key and the identities needed to project any occurrence.
    #[doc(hidden)]
    pub fn rule_key(
        rule_id: &str,
    ) -> Result<WorthQueryApplicationEntityKey<Schema, Entity>, WorthQueryRecurringRuleRefusal>
    {
        let invalid = |_| WorthQueryRecurringRuleRefusal::InvalidRuleKey;
        WorthQueryTemporalIntentIdentity::declare(rule_id).map_err(invalid)?;
        // Revisions and due coordinates can grow after the rule is scheduled.
        occurrence_input_identity(rule_id, u64::MAX, u64::MAX).map_err(invalid)?;
        WorthQueryApplicationEntityKey::new(format!("rule:{rule_id}"))
            .map_err(|_| WorthQueryRecurringRuleRefusal::InvalidRuleKey)
    }
}

#[doc(hidden)]
pub fn recurring_invocation_failure(
    kind: WorthQueryTemporalInvocationFailureKind,
    _cause: impl std::fmt::Debug,
) -> WorthQueryTemporalInvocationFailure {
    WorthQueryTemporalInvocationFailure::new(kind, "Recurring operation refused.".to_owned())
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
        occurrence_input_identity(key.0, key.1, key.2).map_err(|denial| denial.to_string())?;
    let idempotency = WorthQueryTemporalIntentIdempotencyRelation::declare(&key)
        .map_err(|_denial| "Recurring operation refused.".to_owned())?;
    Ok((input, idempotency))
}

fn occurrence_input_identity(
    rule_id: &str,
    revision: u64,
    due_ns: u64,
) -> Result<WorthQueryTemporalOperationInputIdentity, &'static str> {
    WorthQueryTemporalOperationInputIdentity::declare(format!("{rule_id}:{revision}:{due_ns}"))
}

#[cfg(test)]
mod tests {
    use super::{
        recurring_invocation_failure, WorthQueryRecurringNode, WorthQueryRecurringRuleIdentity,
        WorthQueryTemporalInvocationFailureKind,
    };

    struct InvalidRule;

    impl WorthQueryRecurringRuleIdentity for InvalidRule {
        const NODE: &'static str = "rule\0node";
        const CLOCK: &'static str = "rule-clock";
        const PROJECTOR: &'static str = "rule-projector";
        const INVOKER: &'static str = "rule-invoker";
        const PRINCIPAL_SOURCE: &'static str = "rule-principal";
    }

    #[test]
    fn invalid_recurring_node_identity_returns_a_denial() {
        let Err(denial) = WorthQueryRecurringNode::<InvalidRule>::reference() else {
            panic!("invalid identity was accepted");
        };
        assert_eq!(
            denial.detail(),
            "invalid-conditional-node-location-identity"
        );
    }

    #[test]
    fn recurring_framework_failure_redacts_its_cause() {
        let kind = WorthQueryTemporalInvocationFailureKind::InvocationRejected;
        let failure = recurring_invocation_failure(kind, "private storage diagnostic");

        assert_eq!(failure.kind(), kind);
        assert_eq!(failure.detail(), "Recurring operation refused.");
        assert_eq!(failure.domain_refusal(), None);
    }
}
