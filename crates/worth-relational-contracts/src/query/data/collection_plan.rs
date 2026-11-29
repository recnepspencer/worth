//! Collection operators over an already selected set of exact entity IDs.
use crate::aggregate_identity::pinned_witness::RelationalAdjacencyDirection;
use crate::execution::denial_cause::RelationalExecutionDenialCause;
use crate::identity::data::{EntityId, KindId};
use crate::indexes::data::definition::DerivedIndexId;
use worth_foundational::expression_api::{CompiledExpression, ExpressionProfile, ExpressionSchema};
use worth_foundational::facade::{AspectFieldLocator, AspectValue, ScalarAspectType};

/// An exact candidate scope, supplied by the caller's structural selector.
pub struct QueryCollectionScope<'a> {
    pub candidates: &'a [EntityId],
    pub kind: KindId,
    pub predicate: QueryRowPredicate<'a>,
    pub related: &'a [QueryRelatedPredicate<'a>],
    pub relation_fields: &'a [QueryRelationFieldPredicate<'a>],
}

#[derive(Default)]
pub struct QueryRowPredicate<'a> {
    pub identity: Option<worth_foundational::facade::EntityId>,
    pub equalities: Vec<QueryFieldEquals<'a>>,
    pub where_filter: Option<QueryWhereFilter<'a>>,
}

pub struct QueryFieldEquals<'a> {
    pub field: QueryField,
    /// `None` tests for an absent optional field.
    pub expected: Option<&'a AspectValue>,
}

pub struct QueryField {
    pub locator: AspectFieldLocator,
    pub family: ScalarAspectType,
    pub optional: bool,
}

pub struct QueryWhereFilter<'a> {
    pub program: &'a CompiledExpression,
    pub schema: &'a ExpressionSchema,
    pub profile: ExpressionProfile,
    pub fields: Vec<(&'a str, QueryField)>,
    pub constants: Vec<(&'a str, &'a AspectValue, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryRelatedPolarity {
    Exists,
    NotExists,
}

pub struct QueryRelatedPredicate<'a> {
    pub relation_kind: KindId,
    pub direction: RelationalAdjacencyDirection,
    pub polarity: QueryRelatedPolarity,
    pub max_related: Option<std::num::NonZeroU32>,
    pub target_kind: KindId,
    pub target: QueryRowPredicate<'a>,
}

/// Exact equality on an edge field, constrained to the kind of the opposite endpoint.
pub struct QueryRelationFieldPredicate<'a> {
    pub index: DerivedIndexId,
    pub relation_kind: KindId,
    pub locator: &'a AspectFieldLocator,
    pub expected: &'a AspectValue,
    pub direction: worth_foundational::facade::RelationDirection,
    pub polarity: QueryRelatedPolarity,
    pub max_related: Option<std::num::NonZeroU32>,
    pub target_kind: KindId,
    pub target: QueryRowPredicate<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryOrderDirection {
    Ascending,
    Descending,
}

pub struct QueryOrderField {
    pub field: QueryField,
    pub direction: QueryOrderDirection,
}

/// Fields are compared in declaration order, then by ascending exact entity ID.
pub struct QueryCollectionOrdering<'a> {
    pub fields: &'a [QueryOrderField],
}

#[derive(Debug, PartialEq, Eq)]
pub struct KeysetCursor {
    pub values: Vec<AspectValue>,
    pub entity: EntityId,
}

pub enum QueryPageAfter<'a> {
    Cursor(&'a KeysetCursor),
    /// Resolve a root already in this selection against the same pinned image.
    Entity(EntityId),
}

pub struct QueryPageWindow<'a> {
    pub after: Option<QueryPageAfter<'a>>,
    pub page_width: usize,
}

/// The ordinary collection plan runs on the receiving pin's exact data.
/// A caller with a separate work account can admit each prefix before it runs.
pub struct RelationalQueryPlan<'a> {
    pub scope: QueryCollectionScope<'a>,
    pub ordering: Option<QueryCollectionOrdering<'a>>,
    pub window: Option<QueryPageWindow<'a>>,
    pub admit_work: Option<&'a mut dyn FnMut(u64) -> Result<(), RelationalExecutionDenialCause>>,
}
