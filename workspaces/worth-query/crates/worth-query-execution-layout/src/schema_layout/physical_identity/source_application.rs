//! Actual A contracts select physical application roles before any B lowering.
use super::super::registry_lowering::{
    register_application_relation, register_entity_with_contracts,
    LoweredApplicationContractBindings,
};
use super::*;
use worth_query_installation::facade::ApplicationSchemaMember;

pub(super) fn resolve(
    schema: &ErasedApplicationSchemaDeclaration,
    contracts: &LoweredApplicationContractBindings,
    source: &RelationalSchemaRegistry,
    snapshot: &SchemaAuthoritySnapshot,
) -> Result<(BTreeMap<String, KindId>, BTreeMap<String, KindId>), WorthQuerySchemaLayoutDenial> {
    let mut entities = BTreeMap::new();
    let mut relations = BTreeMap::new();
    let mut physical = RelationalSchemaRegistry::new();
    for member in schema.members() {
        let ApplicationSchemaMember::Entity { entity } = member else {
            continue;
        };
        let mut selected = None;
        let mut rejected = None;
        let mut candidates = 0;
        for candidate in snapshot
            .entity_kinds
            .iter()
            .filter(|candidate| &candidate.kind_name == entity)
        {
            candidates += 1;
            let actual = source
                .entity_registration(candidate.kind_id)
                .map_err(relational_schema_denial)?;
            let expected = register_entity_with_contracts(
                RelationalSchemaRegistry::new(),
                &actual.schema_id,
                actual.schema_version_id,
                entity,
                actual.kind_id,
                contracts.by_entity.get(entity).cloned().unwrap_or_default(),
            )?;
            let expected = expected
                .entity_registration(actual.kind_id)
                .map_err(relational_schema_denial)?;
            if let Some(denial) = registration_mismatch::entity(actual, expected) {
                rejected = Some(denial);
            } else if selected.replace(actual.clone()).is_some() {
                return Err(registration_mismatch::mismatch(format!(
                    "entity {entity}: ambiguous original application role"
                )));
            }
        }
        let selected =
            selected.ok_or_else(|| unresolved("entity", entity, candidates, rejected))?;
        entities.insert(entity.clone(), selected.kind_id);
        physical = physical
            .register_entity_kind(selected)
            .map_err(relational_schema_denial)?;
    }
    for member in schema.members() {
        let ApplicationSchemaMember::Relation {
            relation,
            from,
            to,
            integrity,
        } = member
        else {
            continue;
        };
        let mut selected = None;
        let mut rejected = None;
        let mut candidates = 0;
        for candidate in snapshot
            .relation_kinds
            .iter()
            .filter(|candidate| &candidate.kind_name == relation)
        {
            candidates += 1;
            let actual = source
                .relation_registration(candidate.kind_id)
                .map_err(relational_schema_denial)?;
            let expected = register_application_relation(
                physical.clone(),
                &actual.schema_id,
                actual.schema_version_id,
                relation,
                actual.kind_id,
                required_kind(&entities, from)?,
                required_kind(&entities, to)?,
                integrity,
                &entities,
                contracts
                    .by_relation
                    .get(relation)
                    .cloned()
                    .unwrap_or_default(),
            )?;
            let expected = expected
                .relation_registration(actual.kind_id)
                .map_err(relational_schema_denial)?;
            if let Some(denial) = registration_mismatch::relation(actual, expected) {
                rejected = Some(denial);
            } else if selected.replace(actual.kind_id).is_some() {
                return Err(registration_mismatch::mismatch(format!(
                    "relation {relation}: ambiguous original application role"
                )));
            }
        }
        relations.insert(
            relation.clone(),
            selected.ok_or_else(|| unresolved("relation", relation, candidates, rejected))?,
        );
    }
    Ok((entities, relations))
}

fn unresolved(
    class: &str,
    kind: &str,
    candidates: usize,
    rejected: Option<WorthQuerySchemaLayoutDenial>,
) -> WorthQuerySchemaLayoutDenial {
    match (candidates, rejected) {
        (_, None) => registration_mismatch::mismatch(format!(
            "{class} {kind}: kind missing from stored registration"
        )),
        (1, Some(denial)) => denial,
        (_, Some(_)) => registration_mismatch::mismatch(format!(
            "{class} {kind}: no stored candidate matches the installed registration"
        )),
    }
}
