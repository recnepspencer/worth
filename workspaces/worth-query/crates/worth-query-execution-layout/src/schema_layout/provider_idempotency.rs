use crate::denial::WorthQuerySchemaLayoutCause as LayoutCause;
use worth_foundational::facade::{aspects, AspectFieldLocator, AspectIdentity, ScalarAspectType};
use worth_relational::facade::identity::KindId;
use worth_relational::facade::indexes::DerivedIndexId;
use worth_relational::facade::schema::{
    AspectBinding, DeclaredAspectContractBinding, RelationalSchemaRegistry, SchemaId,
    SchemaVersionId,
};

use super::{
    planned_field_locator, register_entity, valid_aspect_key, valid_field_key,
    WorthQuerySchemaLayoutDenial,
};

const ENTITY: &str = "worth-query-provider-idempotency";
const ASPECT: &str = "idempotency";
const KEY_FIELD: &str = "key";
const INTENT_FIELD: &str = "intent";
const OUTCOME_IDENTITY_FIELD: &str = "outcome-identity";
const EMITTED_EFFECT_COUNT_FIELD: &str = "emitted-effect-count";

#[derive(Clone, Debug)]
pub struct WorthQueryProviderIdempotencyLayout {
    pub entity_kind: KindId,
    pub key_locator: AspectFieldLocator,
    pub intent_locator: AspectFieldLocator,
    pub outcome_identity_locator: AspectFieldLocator,
    pub emitted_effect_count_locator: AspectFieldLocator,
    pub key_index_id: DerivedIndexId,
    pub affinity_locator: AspectFieldLocator,
    pub association_locator: AspectFieldLocator,
    pub output_settlement_locator: AspectFieldLocator,
    pub blob_receipt_locator: Option<AspectFieldLocator>,
}

pub(super) fn lower_provider_idempotency(
    registry: RelationalSchemaRegistry,
    schema_id: &SchemaId,
    schema_version_id: SchemaVersionId,
    entity_kind: KindId,
    identity: AspectIdentity,
    blob_receipts: bool,
) -> Result<
    (
        RelationalSchemaRegistry,
        WorthQueryProviderIdempotencyLayout,
    ),
    WorthQuerySchemaLayoutDenial,
> {
    let key_locator = planned_field_locator(ASPECT, KEY_FIELD)?;
    let intent_locator = planned_field_locator(ASPECT, INTENT_FIELD)?;
    let outcome_identity_locator = planned_field_locator(ASPECT, OUTCOME_IDENTITY_FIELD)?;
    let emitted_effect_count_locator = planned_field_locator(ASPECT, EMITTED_EFFECT_COUNT_FIELD)?;
    let affinity_locator = planned_field_locator(ASPECT, "product-affinity")?;
    let association_locator = planned_field_locator(ASPECT, "attempt-association-source")?;
    let output_settlement_locator = planned_field_locator(ASPECT, "output-settlement")?;
    let blob_receipt_locator = blob_receipts
        .then(|| planned_field_locator(ASPECT, "blob-receipt"))
        .transpose()?;
    let shape = aspects()
        .struct_fields()
        .required(KEY_FIELD, ScalarAspectType::String)
        .required(INTENT_FIELD, ScalarAspectType::String)
        .required(OUTCOME_IDENTITY_FIELD, ScalarAspectType::UInt64)
        .required(EMITTED_EFFECT_COUNT_FIELD, ScalarAspectType::UInt64)
        .required("product-affinity", ScalarAspectType::String)
        .required("attempt-association-source", ScalarAspectType::UInt64)
        .required("output-settlement", ScalarAspectType::UInt64);
    let shape = if blob_receipts {
        shape.optional("blob-receipt", ScalarAspectType::InlineBytes)
    } else {
        shape
    };
    let shape = shape
        .finish()
        .map_err(|cause| super::invalid_member(ASPECT).with_cause(LayoutCause::Aspect(cause)))?;
    let contract = aspects()
        .contract()
        .for_key(valid_aspect_key(ASPECT)?)
        .identified_by(identity)
        .at_revision(
            aspects()
                .vocabulary()
                .revision(if blob_receipts { 5 } else { 4 }),
        )
        .struct_aspect(shape);
    let registry = register_entity(
        registry,
        schema_id,
        schema_version_id,
        ENTITY,
        entity_kind,
        vec![DeclaredAspectContractBinding {
            binding: AspectBinding::EntityField {
                field: valid_field_key(ASPECT)?,
            },
            contract,
        }],
    )?;
    Ok((
        registry,
        WorthQueryProviderIdempotencyLayout {
            entity_kind,
            key_locator,
            intent_locator,
            outcome_identity_locator,
            emitted_effect_count_locator,
            key_index_id: DerivedIndexId(0),
            affinity_locator,
            association_locator,
            output_settlement_locator,
            blob_receipt_locator,
        },
    ))
}

pub(super) fn is_blob_binding(
    binding: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBinding,
) -> bool {
    use worth_query_declaration::facade::{
        application_schema::ApplicationScalarValueBinding, blobs::BlobFieldBinding,
    };
    binding.identity() == &BlobFieldBinding::IDENTITY
}

mod court_doors_for_test;
