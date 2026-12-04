//! The positional wire of one schema authority snapshot.
//!
//! `[primary_schema_id, primary_schema_version_id, entity_kinds, relation_kinds,
//! derived_relations, projected_member_domains, content_formats,
//! persistent_name_schemes, kind_name_schemes]`, every slot always present.
//! An entity kind is `[kind_id, kind_name, schema, aspect_plan_revision]`; a
//! relation kind adds `relation_integrity_plan_revision` and its cross-context
//! and cascade-delete digest tags. `schema` is `nil` exactly when the kind
//! belongs to the primary schema and version, and `[schema_id, version]`
//! otherwise, so a single-schema program never repeats its schema identity.
//! The snapshot digest is computed from the parts, never from these bytes.
use super::{
    cascade_delete_policy_tag, cross_context_policy_tag, SchemaAuthorityKindSnapshot,
    SchemaAuthorityRelationSnapshot, SchemaAuthoritySnapshotParts,
};
use crate::schema::data::{SchemaId, SchemaVersionId};
use serde::ser::SerializeTuple;
use serde::{Serialize, Serializer};

pub(super) const PARTS_LEN: usize = 9;
pub(super) const KIND_LEN: usize = 4;
pub(super) const RELATION_LEN: usize = 7;

/// The schema identity a kind inherits, present only when both primary
/// fields are.
pub(super) type Primary<'a> = Option<(&'a SchemaId, SchemaVersionId)>;

pub(super) fn primary(
    schema_id: &Option<SchemaId>,
    version: Option<SchemaVersionId>,
) -> Primary<'_> {
    schema_id.as_ref().zip(version)
}

/// `None` when the kind belongs to the primary schema, its pair otherwise.
pub(super) fn schema_ref<'a>(
    primary: Primary<'_>,
    schema_id: &'a SchemaId,
    version: SchemaVersionId,
) -> Option<(&'a SchemaId, SchemaVersionId)> {
    (primary != Some((schema_id, version))).then_some((schema_id, version))
}

impl Serialize for SchemaAuthoritySnapshotParts {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let primary = primary(&self.primary_schema_id, self.primary_schema_version_id);
        let mut output = serializer.serialize_tuple(PARTS_LEN)?;
        output.serialize_element(&self.primary_schema_id)?;
        output.serialize_element(&self.primary_schema_version_id)?;
        output.serialize_element(&Kinds(primary, &self.entity_kinds))?;
        output.serialize_element(&Relations(primary, &self.relation_kinds))?;
        output.serialize_element(&self.derived_relations)?;
        output.serialize_element(&self.projected_member_domains)?;
        output.serialize_element(&self.content_formats)?;
        output.serialize_element(&self.persistent_name_schemes)?;
        output.serialize_element(&self.kind_name_schemes)?;
        output.end()
    }
}

struct Kinds<'a>(Primary<'a>, &'a [SchemaAuthorityKindSnapshot]);

impl Serialize for Kinds<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.1.iter().map(|kind| {
            (
                kind.kind_id,
                &kind.kind_name,
                schema_ref(self.0, &kind.schema_id, kind.schema_version_id),
                kind.aspect_plan_revision,
            )
        }))
    }
}

struct Relations<'a>(Primary<'a>, &'a [SchemaAuthorityRelationSnapshot]);

impl Serialize for Relations<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.1.iter().map(|kind| {
            (
                kind.kind_id,
                &kind.kind_name,
                schema_ref(self.0, &kind.schema_id, kind.schema_version_id),
                kind.aspect_plan_revision,
                kind.relation_integrity_plan_revision,
                cross_context_policy_tag(kind.cross_context_policy),
                cascade_delete_policy_tag(kind.cascade_delete_policy),
            )
        }))
    }
}
