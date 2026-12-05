//! Portable struct field declarations and their exact canonical codec meaning.
use super::{PortableAspectContractDenial, PortableAspectEvolution};
use crate::aspects::{AbsenceLaw, FieldDeclaration, FieldKey, FieldRequirement, StructAspectShape};
use crate::values::ScalarAspectType;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct PortableFieldDeclaration {
    pub(super) key: FieldKey,
    pub(super) value_type: ScalarAspectType,
    pub(super) requirement: PortableFieldRequirement,
    pub(super) absence: AbsenceLaw,
    pub(super) evolution: PortableAspectEvolution,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) codec: Option<worth_foundational_identities::facade::CanonicalDigestId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) record_format: Option<crate::value_shape::CanonicalRecordFormat>,
}

impl PortableFieldDeclaration {
    pub(super) fn from_declaration(field: &FieldDeclaration) -> Self {
        Self {
            key: field.key().clone(),
            value_type: field.value_type(),
            requirement: field.requirement().into(),
            absence: field.absence(),
            evolution: field.evolution().into(),
            codec: field.codec(),
            record_format: field.record_format().cloned(),
        }
    }
}

pub(super) fn readmit_struct_shape(
    fields: &[PortableFieldDeclaration],
) -> Result<StructAspectShape, PortableAspectContractDenial> {
    let declarations = fields
        .iter()
        .map(|field| {
            FieldDeclaration::new(
                field.key.clone(),
                field.value_type,
                field.requirement.into(),
                field.absence,
                field.evolution.into(),
            )
            .ok_or(PortableAspectContractDenial::InvalidFieldDeclaration)
            .and_then(|declaration| match (field.codec, &field.record_format) {
                (Some(codec), Some(format)) => {
                    Ok(declaration.with_record_codec(codec, format.clone()))
                }
                (Some(codec), None) => Ok(declaration.with_codec(codec)),
                (None, None) => Ok(declaration),
                (None, Some(_)) => Err(PortableAspectContractDenial::InvalidFieldDeclaration),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    StructAspectShape::new(declarations)
        .ok_or(PortableAspectContractDenial::DuplicateFieldDeclaration)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum PortableFieldRequirement {
    Required,
    Optional,
    Defaulted,
}

impl From<FieldRequirement> for PortableFieldRequirement {
    fn from(value: FieldRequirement) -> Self {
        match value {
            FieldRequirement::Required => Self::Required,
            FieldRequirement::Optional => Self::Optional,
            FieldRequirement::Defaulted => Self::Defaulted,
        }
    }
}

impl From<PortableFieldRequirement> for FieldRequirement {
    fn from(value: PortableFieldRequirement) -> Self {
        match value {
            PortableFieldRequirement::Required => Self::Required,
            PortableFieldRequirement::Optional => Self::Optional,
            PortableFieldRequirement::Defaulted => Self::Defaulted,
        }
    }
}
