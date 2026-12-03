use std::collections::BTreeMap;

use worth_foundational::facade::{AspectKey, FieldKey};
use worth_query_installation::facade::ApplicationSchemaMember;
use worth_relational::facade::identity::KindId;

use super::{
    planned_field_locator, required_kind, WorthQueryPrimaryFieldLayout,
    WorthQuerySchemaLayoutDenial,
};

pub(super) fn field_capability_keys<'a>(
    fields: impl IntoIterator<Item = &'a WorthQueryPrimaryFieldLayout>,
) -> BTreeMap<AspectKey, BTreeMap<FieldKey, bool>> {
    let mut keys = BTreeMap::<AspectKey, BTreeMap<FieldKey, bool>>::new();
    for field in fields {
        let aspect = field.locator.aspect().aspect_key().clone();
        let field_key = field
            .locator
            .field_path()
            .fields()
            .first()
            .expect("primary application fields always have a single canonical field")
            .clone();
        let equality = keys
            .entry(aspect)
            .or_default()
            .entry(field_key)
            .or_default();
        *equality |= field.equality_queryable;
    }
    keys
}

pub(super) fn lower_field(
    member: &ApplicationSchemaMember,
    entity_kinds: &BTreeMap<String, KindId>,
    value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
    fields: &mut BTreeMap<(String, String, String), WorthQueryPrimaryFieldLayout>,
) -> Result<(), WorthQuerySchemaLayoutDenial> {
    let ApplicationSchemaMember::Field {
        entity,
        aspect,
        field,
        scalar_family,
        equality_queryable,
        unique,
        ..
    } = member
    else {
        return Ok(());
    };
    fields.insert(
        (entity.clone(), aspect.clone(), field.clone()),
        WorthQueryPrimaryFieldLayout {
            projection_scope: Default::default(),
            requires_record_write: false,
            record_presence: value_bindings
                .fragments()
                .presence_field(entity, aspect)
                .map(|presence| planned_field_locator(aspect, presence.recipe().locus().field()))
                .transpose()?,
            entity_kind: required_kind(entity_kinds, entity)?,
            locator: planned_field_locator(aspect, field)?,
            equality_queryable: *equality_queryable,
            equality_index_id: None,
            signed_aggregate: *scalar_family == worth_foundational::facade::ScalarAspectType::Int64,
            unique: *unique,
        },
    );
    Ok(())
}
