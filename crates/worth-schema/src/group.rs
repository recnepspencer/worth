//! Rules for measured projections and their authored inputs.
use crate::{AspectDecl, AspectMerge, CoDisclosure, Error, IndexDecl};
use std::collections::BTreeMap;
use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

/// The inputs and disclosure owner bound to a measured output.
// v2-guard: plain-data
pub struct GroupProjection {
    pub aspect: SchemaAspectId,
    pub sources: [SchemaAspectId; 3],
    pub owner: TableId,
}

/// Reserve a measured output using the slot and sources of the same declaration.
pub fn install_group(
    slot: usize,
    indexes: &[IndexDecl],
    aspects: &mut BTreeMap<SchemaAspectId, AspectDecl>,
    classes: &mut CoDisclosure,
    units: &mut BTreeMap<SchemaAspectId, &'static str>,
    is_derived: &dyn Fn(SchemaAspectId) -> bool,
) -> Result<Option<GroupProjection>, Error> {
    let Some(IndexDecl::GroupSum {
        aspect,
        sources,
        unit,
    }) = indexes.get(slot).copied()
    else {
        return Ok(None);
    };
    let [reference, bucket, amount] = sources;
    if reference == bucket
        || reference == amount
        || bucket == amount
        || unit.is_empty()
        || units
            .insert(amount, unit)
            .is_some_and(|other| other != unit)
    {
        return Err(Error::Schema(
            "distinct group sources and a fixed unit required",
        ));
    }
    let table = aspects
        .get(&reference)
        .ok_or(Error::UnknownAspect(reference))?
        .table();
    let owner = classes.bind_reference(table, reference)?;
    for input in sources {
        let field = aspects.get(&input).ok_or(Error::UnknownAspect(input))?;
        if field.table() != table
            || field.policies() != [FieldPolicy::Open]
            || matches!(
                field.merge(),
                AspectMerge::AdditiveSet | AspectMerge::Counter { .. }
            )
            || !field.index_sources.is_empty()
            || is_derived(input)
        {
            return Err(Error::Schema(
                "group sources are authored open scalar fields of one child",
            ));
        }
    }
    if aspects.contains_key(&aspect)
        || is_derived(aspect)
        || indexes.iter().filter(|i| i.aspect() == aspect).count() != 1
    {
        return Err(Error::Schema("group output is reserved"));
    }
    let mut output = AspectDecl::fields(aspect, table, &[FieldPolicy::Open; 3])
        .projected_from(Box::new(sources), None);
    output.group_slot = Some(slot);
    aspects.insert(aspect, output);
    Ok(Some(GroupProjection {
        aspect,
        sources,
        owner,
    }))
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
