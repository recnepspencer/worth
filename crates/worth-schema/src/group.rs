//! Rules for measured projections and their authored inputs.
use crate::{AspectDecl, CoDisclosure, Error, MergeLaw};
use std::collections::BTreeMap;
use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

/// Reserve a private projection. Every cell inherits the strictest source policy.
pub fn install_group(
    slot: usize,
    aspect: SchemaAspectId,
    sources: &[SchemaAspectId],
    open_prefix: usize,
    aspects: &mut BTreeMap<SchemaAspectId, AspectDecl>,
    classes: &mut CoDisclosure,
) -> Result<TableId, Error> {
    let reference = *sources.first().ok_or(Error::Schema("missing owner"))?;
    let table = aspects
        .get(&reference)
        .ok_or(Error::UnknownAspect(reference))?
        .table();
    let owner = classes.bind_reference(table, reference)?;
    let mut policies = Vec::new();
    for (i, &input) in sources.iter().enumerate() {
        let field = aspects.get(&input).ok_or(Error::UnknownAspect(input))?;
        let [policy] = field.policies() else {
            return Err(Error::Schema("expected scalar input"));
        };
        if field.table() != table
            || (i < open_prefix && *policy != FieldPolicy::Open)
            || matches!(field.merge(), MergeLaw::AdditiveSet | MergeLaw::DeltaSum)
            || !field.index_sources.is_empty()
        {
            return Err(Error::Schema("expected local scalar inputs"));
        }
        policies.push(*policy);
    }
    let policy =
        FieldPolicy::fed(policies).ok_or(Error::Schema("incompatible reduction policies"))?;
    let mut output = AspectDecl::fields(aspect, table, &vec![policy; sources.len()])
        .projected_from(sources.into(), None);
    output.group_slot = Some(slot);
    if aspects.insert(aspect, output).is_some() {
        return Err(Error::Schema("group output is reserved"));
    }
    Ok(owner)
}

pub fn contribution(
    owner: TableId,
    fields: [Option<&[Value]>; 3],
) -> Result<(EntityId, i64, i64), &'static str> {
    match fields {
        [Some([Value::Entity(id)]), Some([Value::Int(bucket)]), Some([Value::Int(amount)])]
            if id.table() == owner =>
        {
            Ok((*id, *bucket, *amount))
        }
        _ => Err("missing or invalid group contribution"),
    }
}
