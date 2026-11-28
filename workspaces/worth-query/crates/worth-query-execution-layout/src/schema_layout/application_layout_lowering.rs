use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::{AspectKey, FieldKey};
use worth_query_installation::facade::{
    ApplicationSchemaMember, ErasedApplicationSchemaDeclaration,
};
use worth_relational::facade::identity::KindId;

use super::{
    planned_field_locator, required_kind, WorthQueryPrimaryFieldLayout,
    WorthQueryPrimaryRelationLayout, WorthQuerySchemaLayoutDenial,
};

pub(super) fn field_capability_keys<'a>(
    fields: impl IntoIterator<Item = &'a WorthQueryPrimaryFieldLayout>,
) -> BTreeMap<AspectKey, BTreeSet<FieldKey>> {
    let mut keys = BTreeMap::<AspectKey, BTreeSet<FieldKey>>::new();
    for field in fields {
        let aspect = field.locator.aspect().aspect_key().clone();
        let field_key = field
            .locator
            .field_path()
            .fields()
            .first()
            .expect("primary application fields always have a single canonical field")
            .clone();
        keys.entry(aspect).or_default().insert(field_key);
    }
    keys
}

pub(super) fn lower_relation_layouts(
    schema: &ErasedApplicationSchemaDeclaration,
    entity_kinds: &BTreeMap<String, KindId>,
    relation_kinds: &BTreeMap<String, KindId>,
) -> Result<BTreeMap<String, WorthQueryPrimaryRelationLayout>, WorthQuerySchemaLayoutDenial> {
    schema
        .members()
        .iter()
        .filter_map(|member| match member {
            ApplicationSchemaMember::Relation {
                relation,
                from,
                to,
                integrity,
            } => Some((relation, from, to, integrity)),
            _ => None,
        })
        .map(|(relation, from, to, integrity)| {
            Ok((
                relation.clone(),
                WorthQueryPrimaryRelationLayout {
                    kind: required_kind(relation_kinds, relation)?,
                    from: required_kind(entity_kinds, from)?,
                    to: required_kind(entity_kinds, to)?,
                    source_max: integrity.cardinality.source_max,
                    orbit: integrity.orbit,
                },
            ))
        })
        .collect()
}

pub(super) fn lower_fields(
    schema: &ErasedApplicationSchemaDeclaration,
    entity_kinds: &BTreeMap<String, KindId>,
    value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
) -> Result<
    BTreeMap<(String, String, String), WorthQueryPrimaryFieldLayout>,
    WorthQuerySchemaLayoutDenial,
> {
    schema
        .members()
        .iter()
        .filter_map(|member| match member {
            ApplicationSchemaMember::Field {
                entity,
                aspect,
                field,
                scalar_family,
                equality_queryable,
                unique,
                ..
            } => Some((
                entity,
                aspect,
                field,
                scalar_family,
                equality_queryable,
                unique,
            )),
            _ => None,
        })
        .map(
            |(entity, aspect, field, scalar_family, equality_queryable, unique)| {
                Ok((
                    (entity.clone(), aspect.clone(), field.clone()),
                    WorthQueryPrimaryFieldLayout {
                        record_presence: value_bindings
                            .fragments()
                            .presence_field(entity, aspect)
                            .map(|presence| {
                                planned_field_locator(aspect, presence.recipe().locus().field())
                            })
                            .transpose()?,
                        entity_kind: required_kind(entity_kinds, entity)?,
                        locator: planned_field_locator(aspect, field)?,
                        equality_queryable: *equality_queryable,
                        equality_index_id: None,
                        signed_aggregate: *scalar_family
                            == worth_foundational::facade::ScalarAspectType::Int64,
                        unique: *unique,
                    },
                ))
            },
        )
        .collect()
}
