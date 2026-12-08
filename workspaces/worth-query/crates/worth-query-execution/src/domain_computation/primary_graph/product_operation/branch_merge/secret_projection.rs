use worth_foundational::facade::{AspectValue, SecretEnvelopeV1, SecretFieldSummary};
use worth_relational::facade::identity::KindId;

use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;

use super::policies::FieldRef;

pub(super) fn is_secret(
    layout: &WorthQueryPrimaryGraphLayout,
    kind: KindId,
    field: &FieldRef,
) -> bool {
    layout.entity_name(kind).is_some_and(|entity| {
        layout.is_secret_field(entity, field.aspect.as_str(), field.field.as_str())
    })
}

pub(super) fn summary(value: &AspectValue) -> Option<SecretFieldSummary> {
    let AspectValue::InlineBytes(bytes) = value else {
        return None;
    };
    Some(SecretEnvelopeV1::decode(bytes).ok()?.summary().clone())
}

pub(super) fn comparison_bytes(summary: Option<&SecretFieldSummary>) -> Vec<u8> {
    summary.map_or_else(Vec::new, |summary| {
        let mut bytes = summary.digest.bytes().to_vec();
        bytes.extend_from_slice(&summary.key_version.get().to_le_bytes());
        bytes.extend_from_slice(summary.kms_scope.as_str().as_bytes());
        bytes
    })
}
