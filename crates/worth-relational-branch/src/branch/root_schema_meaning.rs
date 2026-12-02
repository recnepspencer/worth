use crate::schema::data::{
    EntityKindRegistration, RelationKindRegistration, RelationalSchemaRegistry,
};
use worth_relational_contracts::internal_port::schema::data::RelationalSchemaRegistryFieldsPort as _;

/// Executable meaning ignores only each kind's schema basis (`schema_id`,
/// `schema_version_id`). Comparison borrows both registries; the exhaustive
/// destructuring below refuses to compile when a kind gains a field.
pub(super) fn registry_meaning_matches(
    source: &RelationalSchemaRegistry,
    target: &RelationalSchemaRegistry,
) -> bool {
    if std::ptr::eq(source, target) {
        return true;
    }
    source
        .owner_content_formats()
        .declares_same_schema(target.owner_content_formats())
        && derived_parts(source).eq(derived_parts(target))
        && source.persistent_name_schemes() == target.persistent_name_schemes()
        && source.kind_name_schemes_map() == target.kind_name_schemes_map()
        && kinds_match(
            source.owner_entity_kinds(),
            target.owner_entity_kinds(),
            entity_meaning_matches,
        )
        && kinds_match(
            source.owner_relation_kinds(),
            target.owner_relation_kinds(),
            relation_meaning_matches,
        )
}

fn derived_parts(
    registry: &RelationalSchemaRegistry,
) -> impl Iterator<Item = &crate::derived_relation::definition::DerivedRelationDefinitionParts> {
    registry
        .owner_derived_relations()
        .values()
        .map(|entry| &entry.parts)
}

fn kinds_match<Kind>(
    source: &std::collections::BTreeMap<crate::identity::data::KindId, Kind>,
    target: &std::collections::BTreeMap<crate::identity::data::KindId, Kind>,
    same: fn(&Kind, &Kind) -> bool,
) -> bool {
    source.len() == target.len()
        && source.iter().all(|(kind_id, source_kind)| {
            target
                .get(kind_id)
                .is_some_and(|target_kind| same(source_kind, target_kind))
        })
}

fn entity_meaning_matches(
    source: &EntityKindRegistration,
    target: &EntityKindRegistration,
) -> bool {
    let EntityKindRegistration {
        kind_id,
        kind_name,
        schema_id: _,
        schema_version_id: _,
        aspect_contract_declarations,
    } = target;
    source.kind_id == *kind_id
        && source.kind_name == *kind_name
        && source.aspect_contract_declarations == *aspect_contract_declarations
}

fn relation_meaning_matches(
    source: &RelationKindRegistration,
    target: &RelationKindRegistration,
) -> bool {
    let RelationKindRegistration {
        kind_id,
        kind_name,
        schema_id: _,
        schema_version_id: _,
        cross_context_policy,
        cascade_delete_policy,
        aspect_contract_declarations,
        relation_integrity,
    } = target;
    source.kind_id == *kind_id
        && source.kind_name == *kind_name
        && source.cross_context_policy == *cross_context_policy
        && source.cascade_delete_policy == *cascade_delete_policy
        && source.aspect_contract_declarations == *aspect_contract_declarations
        && source.relation_integrity == *relation_integrity
}
