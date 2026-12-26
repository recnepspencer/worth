//! Queries: parameterized reads of one entity, filtered and ordered after
//! disclosure.

use worth_authz::{Ability, RowOrder, SortDirection};
use worth_expr::{ExpressionType, IntegerType};
use worth_value::{Value, ValueKind};

use super::entity::{EntityDecl, WorthEntity};
use crate::field::FieldType;
use crate::filter::ExpressionFilter;
use crate::{Error, FieldId, FieldRef};

/// How a parameter compares with its field: the one comparison authz
/// decides over disclosed values.
pub use worth_authz::Comparison as CompareOp;

/// Query predicates operate on disclosed values only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParamOp {
    Compare(CompareOp),
    /// The field equals one of the call's values, however many it gives.
    Member,
    Overlaps {
        partition: Option<u16>,
    },
}

/// One query parameter bound to the field it compares with. The parameter
/// and the field have the same type by construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParamDecl {
    name: &'static str,
    field: FieldId,
    op: ParamOp,
}

impl ParamDecl {
    pub const fn new<E: WorthEntity, T: FieldType, const I: u16>(
        name: &'static str,
        field: FieldRef<E, T, I>,
        op: CompareOp,
    ) -> Self {
        Self {
            name,
            field: field.id(),
            op: ParamOp::Compare(op),
        }
    }

    /// A parameter holding a set of values, one of which the field equals.
    pub const fn member<E: WorthEntity, T: FieldType, const I: u16>(
        name: &'static str,
        field: FieldRef<E, T, I>,
    ) -> Self {
        Self {
            name,
            field: field.id(),
            op: ParamOp::Member,
        }
    }

    pub const fn overlaps<E: WorthEntity, T: FieldType, const I: u16>(
        name: &'static str,
        field: FieldRef<E, T, I>,
        partition: Option<u16>,
    ) -> Self {
        assert!(
            T::SHAPE.spatial_dimensions().is_some(),
            "overlaps requires a SpatialBox field"
        );
        Self {
            name,
            field: field.id(),
            op: ParamOp::Overlaps { partition },
        }
    }

    pub const fn partition<E: WorthEntity, T: FieldType, const I: u16>(
        field: FieldRef<E, T, I>,
    ) -> u16 {
        field.position()
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The compared field; assembly refuses one of another entity.
    pub const fn field(&self) -> FieldId {
        self.field
    }

    pub const fn op(&self) -> ParamOp {
        self.op
    }
}

/// One sort key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OrderDecl {
    field: FieldId,
    direction: SortDirection,
}

impl OrderDecl {
    pub const fn new<E: WorthEntity, T: FieldType, const I: u16>(
        field: FieldRef<E, T, I>,
        direction: SortDirection,
    ) -> Self {
        Self {
            field: field.id(),
            direction,
        }
    }

    /// The sorted field; assembly refuses one of another entity.
    pub const fn field(&self) -> FieldId {
        self.field
    }

    pub const fn direction(&self) -> SortDirection {
        self.direction
    }
}

/// Who may run a query. Every query declares one; assembly refuses a query
/// without it, so no read is authorized by omission.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum QueryAuthority {
    /// Any principal may run it; row and field disclosure still filter
    /// what it returns.
    Public,
    /// The caller must hold the ability on the branch it reads; disclosure
    /// then filters rows and fields as for any read.
    Requires(Ability),
}

/// The declaration of one query over rows of one entity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueryDecl {
    name: &'static str,
    from: &'static str,
    authority: Option<QueryAuthority>,
    params: &'static [ParamDecl],
    filter: Option<&'static str>,
    order: &'static [OrderDecl],
    select: &'static [FieldId],
    limit: Option<u32>,
    require_index: bool,
}

impl QueryDecl {
    pub const fn new(name: &'static str, from: &'static str) -> Self {
        Self {
            name,
            from,
            authority: None,
            params: &[],
            filter: None,
            order: &[],
            select: &[],
            limit: None,
            require_index: false,
        }
    }

    /// Any principal may run the query.
    pub const fn public(self) -> Self {
        Self {
            authority: Some(QueryAuthority::Public),
            ..self
        }
    }

    /// Only a caller holding `ability` may run the query.
    pub const fn requires(self, ability: Ability) -> Self {
        Self {
            authority: Some(QueryAuthority::Requires(ability)),
            ..self
        }
    }

    pub const fn params(self, params: &'static [ParamDecl]) -> Self {
        Self { params, ..self }
    }

    /// A constant boolean expression over the entity's fields, in the
    /// expression language.
    pub const fn filter(self, source: &'static str) -> Self {
        Self {
            filter: Some(source),
            ..self
        }
    }

    pub const fn order(self, order: &'static [OrderDecl]) -> Self {
        Self { order, ..self }
    }

    /// Rows show only these fields and those the query compares, filters
    /// or orders by; with none selected, every field.
    pub const fn select(self, select: &'static [FieldId]) -> Self {
        Self { select, ..self }
    }

    /// Refuse assembly unless an index narrows every call, by a parameter
    /// or a constant the filter compares a field with.
    pub const fn require_index(self) -> Self {
        Self {
            require_index: true,
            ..self
        }
    }

    pub const fn requires_index(&self) -> bool {
        self.require_index
    }

    pub const fn limit(self, limit: u32) -> Self {
        Self {
            limit: Some(limit),
            ..self
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn from(&self) -> &'static str {
        self.from
    }

    /// The declared authority; `None` only on a hand-built declaration that
    /// program assembly refuses.
    pub const fn authority(&self) -> Option<QueryAuthority> {
        self.authority
    }

    pub const fn param_decls(&self) -> &'static [ParamDecl] {
        self.params
    }

    pub const fn order_decls(&self) -> &'static [OrderDecl] {
        self.order
    }

    pub const fn selected(&self) -> &'static [FieldId] {
        self.select
    }

    pub const fn filter_source(&self) -> Option<&'static str> {
        self.filter
    }

    pub const fn row_limit(&self) -> Option<u32> {
        self.limit
    }

    /// The declared sort keys over disclosed rows.
    pub fn row_order(&self) -> RowOrder {
        self.order.iter().fold(RowOrder::new(), |order, key| {
            order.then_by(key.field.index(), key.direction)
        })
    }

    /// Admits the filter over `entity`'s fields, or refuses with the reason.
    pub(crate) fn admit_filter(
        &self,
        entity: &EntityDecl,
    ) -> Result<Option<ExpressionFilter>, Error> {
        let Some(source) = self.filter else {
            return Ok(None);
        };
        let refuse = |reason: String| Error::Filter {
            query: self.name.to_owned(),
            reason,
        };
        super::expression::admit_over(entity.field_decls(), source)
            .map(Some)
            .map_err(refuse)
    }
}

/// The expression type a filter sees for a field of `kind`, if filters may
/// read it at all.
pub(crate) fn operand_type(kind: ValueKind) -> Option<ExpressionType> {
    Some(match kind {
        ValueKind::Bool => ExpressionType::Bool,
        ValueKind::Int => ExpressionType::INT64,
        ValueKind::UInt => ExpressionType::Integer(IntegerType::UInt64),
        ValueKind::Float => ExpressionType::Float64,
        ValueKind::Decimal => ExpressionType::Decimal,
        ValueKind::Text => ExpressionType::String,
        ValueKind::Bytes => ExpressionType::Bytes,
        ValueKind::Date => ExpressionType::Date,
        ValueKind::BigInt
        | ValueKind::Timestamp
        | ValueKind::Entity
        | ValueKind::Name
        | ValueKind::Blob
        | ValueKind::Secret
        | ValueKind::Stamp => return None,
    })
}

/// A scalar comparison operand or a set of equality alternatives.
/// An omitted scalar skips the condition. An empty set matches no row.
#[derive(Clone, Debug)]
pub enum QueryParam {
    Scalar(Option<Value>),
    In(Vec<Value>),
}

/// A query type; its fields are the query's parameters.
// v2-guard: law-trait
pub trait WorthQuery: 'static {
    type From: WorthEntity;
    const QUERY: QueryDecl;

    /// The parameter values, in [`QueryDecl::param_decls`] order.
    fn into_params(self) -> Result<Vec<QueryParam>, Error>;
}
