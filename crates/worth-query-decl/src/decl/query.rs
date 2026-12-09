//! Queries: parameterized reads of one entity, filtered and ordered after
//! disclosure.

use worth_authz::{Ability, RowFilter, RowOrder, SortDirection};
use worth_expr::{
    ExpressionDraft, ExpressionFunctionCatalog, ExpressionProfile, ExpressionSchema,
    ExpressionType, IntegerType,
};
use worth_value::{Value, ValueKind};

use super::entity::{EntityDecl, WorthEntity};
use crate::field::FieldType;
use crate::{Error, ExpressionFilter, FieldId, FieldRef};

/// How a parameter compares with its field.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// One query parameter bound to the field it compares with. The parameter
/// and the field have the same type by construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParamDecl {
    name: &'static str,
    field: FieldId,
    op: CompareOp,
}

impl ParamDecl {
    pub const fn new<E: WorthEntity, T: FieldType>(
        name: &'static str,
        field: FieldRef<E, T>,
        op: CompareOp,
    ) -> Self {
        Self {
            name,
            field: field.id(),
            op,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The compared field; assembly refuses one of another entity.
    pub const fn field(&self) -> FieldId {
        self.field
    }

    pub const fn op(&self) -> CompareOp {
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
    pub const fn new<E: WorthEntity, T: FieldType>(
        field: FieldRef<E, T>,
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
    limit: Option<u32>,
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
            limit: None,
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
    pub(crate) fn admit_filter(&self, entity: &EntityDecl) -> Result<Option<RowFilter>, Error> {
        let Some(source) = self.filter else {
            return Ok(None);
        };
        let refuse = |reason: String| Error::Filter {
            query: self.name.to_owned(),
            reason,
        };
        let mut schema = ExpressionSchema::builder();
        let mut bindings = Vec::new();
        for (index, field) in entity.field_decls().iter().enumerate() {
            if let Some(ty) = operand_type(field.shape().kind()) {
                schema = schema
                    .operand(field.name(), ty)
                    .map_err(|e| refuse(e.to_string()))?;
                bindings.push((field.name(), index));
            }
        }
        let schema = schema.build();
        let profile = ExpressionProfile::interactive();
        let catalog = ExpressionFunctionCatalog::builder(&schema, profile).build();
        let admitted = ExpressionDraft::parse(source)
            .and_then(|draft| draft.admit(&schema, &catalog, profile))
            .map_err(|e| refuse(e.to_string()))?;
        ExpressionFilter::new(&admitted, &schema, &bindings)
            .map(|filter| Some(filter.into()))
            .map_err(|e| refuse(e.to_string()))
    }
}

/// The expression type a filter sees for a field of `kind`, if filters may
/// read it at all.
fn operand_type(kind: ValueKind) -> Option<ExpressionType> {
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

/// A query type; its fields are the query's parameters.
// v2-guard: law-trait
pub trait WorthQuery: 'static {
    type From: WorthEntity;
    const QUERY: QueryDecl;

    /// The parameter values, in [`QueryDecl::param_decls`] order.
    fn into_params(self) -> Result<Vec<Option<Value>>, Error>;
}
