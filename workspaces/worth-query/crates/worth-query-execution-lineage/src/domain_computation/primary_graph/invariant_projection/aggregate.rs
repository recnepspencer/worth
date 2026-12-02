//! Exclusive incoming aggregate projection.
//!
//! The public reader method is deliberately only the phase coordinator. Each
//! phase owns a sealed output whose fields cannot be assembled by a sibling.

pub mod execution;
pub mod validated_plan;

use worth_query_installation::facade::{
    ApplicationRelationRef, ApplicationSchema, ApplicationSignedAggregateValueBinding,
};

use super::{WorthQueryApplicationInvariantProjectionReader, WorthQueryInvariantEntityIdentity};

/// Why an aggregate over incoming relations could not be computed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInvariantAggregateDenialKind {
    /// The caller's read request stopped.
    ReadExecution(
        Result<
            crate::domain_computation::WorthQueryProviderSessionDenialKind,
            crate::domain_computation::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    /// The relation is not installed.
    RelationNotInstalled,
    /// The summed field is not installed.
    FieldNotInstalled,
    /// The target identity came from a different projection authority.
    ForeignIdentity,
    /// The aggregate exceeded the projection's work budget.
    WorkBudgetExceeded,
    /// A stored value is not a valid scalar for the field.
    InvalidScalar,
    /// The sum overflowed.
    ArithmeticOverflow,
    /// The count of contributing sources overflowed.
    SourceCountOverflow,
    /// A source is not related to the target exactly once through the relation.
    AmbiguousSourceRelation,
}

/// Refusal to compute an aggregate over incoming relations.
///
/// [`Self::kind`] says why and [`Self::member`] names the relation or field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryInvariantAggregateDenial {
    kind: WorthQueryInvariantAggregateDenialKind,
    member: String,
}

/// A field summed over the sources exclusively related to one target, with the
/// number of sources that contributed.
///
/// Returned by `summarize_exclusive_incoming`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryInvariantAggregate<Value> {
    value: Value,
    source_count: u64,
}

impl<Value> WorthQueryInvariantAggregate<Value> {
    /// The sum a commit-boundary invariant's view computed of its own snapshot.
    pub const fn new(value: Value, source_count: u64) -> Self {
        Self {
            value,
            source_count,
        }
    }

    pub const fn value(&self) -> &Value {
        &self.value
    }

    pub const fn source_count(&self) -> u64 {
        self.source_count
    }

    pub fn into_value(self) -> Value {
        self.value
    }
}

impl WorthQueryInvariantAggregateDenial {
    pub const fn kind(&self) -> WorthQueryInvariantAggregateDenialKind {
        self.kind
    }

    pub fn member(&self) -> &str {
        &self.member
    }
}

impl<Schema> WorthQueryApplicationInvariantProjectionReader<'_, Schema>
where
    Schema: ApplicationSchema,
{
    pub fn summarize_exclusive_incoming<Relation, From, To, Aspect, Field, Value>(
        &mut self,

        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        field: Field,
        target: &WorthQueryInvariantEntityIdentity<Schema, To>,
    ) -> Result<WorthQueryInvariantAggregate<Value>, WorthQueryInvariantAggregateDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = From,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::Binding: ApplicationSignedAggregateValueBinding,
    {
        let execution = self.execution;
        let plan = validated_plan::ValidatedAggregatePlan::validate(self, relation, field, target)?;
        execution::execute::<Schema, Field::Binding>(execution, self, plan)
    }
}

fn denial(
    kind: WorthQueryInvariantAggregateDenialKind,
    member: impl Into<String>,
) -> WorthQueryInvariantAggregateDenial {
    WorthQueryInvariantAggregateDenial {
        kind,
        member: member.into(),
    }
}

worth_query_admission::query_denial_report!(WorthQueryInvariantAggregateDenial, forwarding kind);
worth_query_admission::query_denial_report!(
    WorthQueryInvariantAggregateDenialKind, "query.invariant.aggregate", "The invariant aggregate could not be computed.",
    match {
        Self::ReadExecution(Ok(cause)) => (from cause),
        Self::ReadExecution(Err(cause)) => (from cause),
        Self::RelationNotInstalled | Self::FieldNotInstalled => (NotFound),
        Self::ForeignIdentity => (Authorization),
        Self::WorkBudgetExceeded | Self::ArithmeticOverflow | Self::SourceCountOverflow => (Exhausted),
        Self::AmbiguousSourceRelation | Self::InvalidScalar => (Invariant),
    }
);
