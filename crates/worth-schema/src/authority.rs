//! Principal table and path predicate validation.
use crate::{AspectDecl, Error};
use std::collections::{BTreeMap, BTreeSet};
use worth_authz::{FieldPolicy, Hop, RebacPolicy, RelationKind};
use worth_id::{SchemaAspectId, TableId};

/// Refuses a principal table the schema does not declare, and a path rule
/// whose hop predicate compares a field not open to every reader: its
/// outcome is visible to every reader it decides.
pub fn validate_authority(
    principal: Option<TableId>,
    tables: &BTreeSet<TableId>,
    policy: &RebacPolicy,
    aspects: &BTreeMap<SchemaAspectId, AspectDecl>,
) -> Result<(), Error> {
    if let Some(table) = principal
        && !tables.contains(&table)
    {
        return Err(Error::UnknownTable(table));
    }
    if policy
        .deciding_relations()
        .contains(&RelationKind::new(u32::MAX))
    {
        return Err(Error::Schema(
            "a policy rule cannot use the reserved record-reference relation",
        ));
    }
    let hops = policy.path_rules().iter().flat_map(|rule| rule.hops());
    for predicate in hops.filter_map(Hop::predicate) {
        let field = predicate.field();
        if aspects
            .get(&field.aspect())
            .ok_or(Error::UnknownAspect(field.aspect()))?
            .field_policy(field.index())
            != Some(FieldPolicy::Open)
        {
            return Err(Error::Schema(
                "a path rule compares a field that is not open to every reader",
            ));
        }
    }
    Ok(())
}
