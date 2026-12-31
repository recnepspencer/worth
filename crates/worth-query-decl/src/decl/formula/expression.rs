use super::{
    AdmittedExpression, BoundExpression, ExpressionDraft, ExpressionSchema, ExpressionType,
    ExpressionTypeName, ExpressionValue, FieldDecl, FormulaRefusal, OwnerScope, Value, ValueKind,
    OWNER,
};

pub(super) fn uses(admitted: &AdmittedExpression, name: &str) -> bool {
    admitted.slots().any(|(slot, _)| slot == name)
}

/// The operand type of `field` when a formula may read it: a required
/// scalar the expression language reads, not holding an evolving type; a
/// formula field reads as its value.
pub(super) fn readable(field: &FieldDecl) -> Option<ExpressionType> {
    let shape = field.shape();
    if shape.is_optional() || field.members().is_some() || field.identity().evolves() {
        return None;
    }
    ExpressionType::from_value_kind(field.formula().unwrap_or(shape.kind())).ok()
}

pub(super) fn admit_in(
    fields: &[FieldDecl],
    owner: Option<OwnerScope<'_>>,
    source: &ExpressionDraft,
    expected: &ExpressionType,
) -> Result<(AdmittedExpression, ExpressionSchema), FormulaRefusal> {
    let schema = admitted_schema(fields, owner).map_err(FormulaRefusal::whole)?;
    let admitted = BoundExpression::admit(
        source,
        &schema,
        Some(expected),
        worth_expr::ExpressionProfile::interactive(),
    )?;
    Ok((admitted, schema))
}

/// Every readable field of the row as an operand, and the owner as one
/// record operand of the owner fields `owner` declares.
pub(super) fn admitted_schema(
    fields: &[FieldDecl],
    owner: Option<OwnerScope<'_>>,
) -> Result<ExpressionSchema, String> {
    let mut schema = ExpressionSchema::builder();
    if let Some((via, owned, declared)) = owner {
        let record = (declared.iter())
            .filter_map(|index| owned.get(*index))
            .filter_map(|field| readable(field).map(|ty| (field.name(), ty)));
        let name = ExpressionTypeName::new(OWNER, 1).map_err(|e| e.to_string())?;
        schema = (schema.record(OWNER, 1, record))
            .and_then(|schema| schema.operand(via, ExpressionType::Record(name)))
            .map_err(|e| e.to_string())?;
    }
    for field in fields {
        if let Some(ty) = readable(field) {
            schema = schema
                .operand(field.name(), ty)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(schema.build())
}

/// The expression type a formula of `kind` computes: an integer, a
/// decimal or a boolean.
pub(super) fn result_type(kind: ValueKind) -> Option<ExpressionType> {
    let computed = matches!(
        kind,
        ValueKind::Int | ValueKind::UInt | ValueKind::Decimal | ValueKind::Bool
    );
    computed
        .then(|| ExpressionType::from_value_kind(kind).ok())
        .flatten()
}

/// `result` as a stored value of `kind`; `None` for a kind no formula
/// computes, or a result not of it.
pub(super) fn output(kind: ValueKind, result: &ExpressionValue) -> Option<Value> {
    match kind {
        ValueKind::Int => result
            .as_integer()
            .and_then(|v| i64::try_from(v).ok())
            .map(Value::Int),
        ValueKind::UInt => result
            .as_integer()
            .and_then(|v| u64::try_from(v).ok())
            .map(Value::UInt),
        ValueKind::Decimal => result.as_decimal().map(Value::decimal),
        ValueKind::Bool => result.as_bool().map(Value::Bool),
        ValueKind::Float
        | ValueKind::BigInt
        | ValueKind::Text
        | ValueKind::Bytes
        | ValueKind::Date
        | ValueKind::Timestamp
        | ValueKind::Entity
        | ValueKind::Name
        | ValueKind::Blob
        | ValueKind::Secret
        | ValueKind::Stamp => None,
    }
}
