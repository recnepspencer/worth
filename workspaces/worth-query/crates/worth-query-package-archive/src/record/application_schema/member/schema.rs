use crate::record::application_schema::wire_vocabulary;
use worth_foundational::facade::{AspectContractRevision, AspectIdentity};
use worth_query_declaration::facade::application_schema::{
    ApplicationRelationIntegrity, ApplicationSchemaMember,
};

use crate::binary_encoding::BinaryEncodingSink;
use crate::binary_input::BinaryInput;
use crate::denial::{
    WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
};

use super::super::super::foundational_aspect;
use super::super::{
    canonical_value_reference,
    wire_vocabulary::{decode_optional, write_optional},
};
use crate::record::decode_budget::RecordDecodeAttempt;
mod relation_integrity;

pub(super) const CANONICAL_FIELD_TAG: u16 = 62;
pub(super) const GLOBAL_SUBJECT_BINDING_TAG: u16 = 69;

pub(super) fn field_tag(member: &ApplicationSchemaMember) -> u16 {
    match member {
        ApplicationSchemaMember::Field {
            canonical: Some(_), ..
        } => CANONICAL_FIELD_TAG,
        ApplicationSchemaMember::Field {
            content_format: Some(_),
            frame: Some(_),
            ..
        } => 54,
        ApplicationSchemaMember::Field {
            content_format: Some(_),
            ..
        } => 53,
        ApplicationSchemaMember::Field { frame: Some(_), .. } => 25,
        ApplicationSchemaMember::Field { .. } => 3,
        _ => unreachable!("field tag requires a field member"),
    }
}

pub(super) fn is_field_tag(tag: u16) -> bool {
    matches!(tag, 3 | 25 | 53 | 54 | CANONICAL_FIELD_TAG)
}

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    member: &ApplicationSchemaMember,
) -> Result<(), Denial> {
    match member {
        ApplicationSchemaMember::ContentFormat { declaration } => {
            output.raw_bytes(&declaration.identity)?;
            output.text(&declaration.name)?;
            output.u32(declaration.version)?;
            output.u64(declaration.maximum_frame_bytes)
        }
        ApplicationSchemaMember::Entity { entity } => output.text(entity),
        ApplicationSchemaMember::Aspect {
            entity,
            aspect,
            identity,
            revision,
            absence,
        } => {
            output.text(entity)?;
            output.text(aspect)?;
            output.u64(identity.0)?;
            output.u64(revision.0)?;
            super::super::super::foundational_aspect::write_absence(output, *absence)
        }
        ApplicationSchemaMember::Field { .. } => write_field(output, member),
        ApplicationSchemaMember::Relation { .. } => write_relation(output, member),
        ApplicationSchemaMember::PrincipalBinding {
            binding,
            global_source,
            mapping_entity,
            identity_aspect,
            identity_field,
            status_aspect,
            status_field,
            target_relation,
            principal_entity,
            principal_identity_aspect,
            principal_identity_field,
            principal_identity_scalar_family,
            principal_identity_value_type,
        } => {
            for value in [
                binding,
                mapping_entity,
                identity_aspect,
                identity_field,
                status_aspect,
                status_field,
                target_relation,
                principal_entity,
                principal_identity_aspect,
                principal_identity_field,
            ] {
                output.text(value)?;
            }
            foundational_aspect::write_scalar_type(output, *principal_identity_scalar_family)?;
            output.text(principal_identity_value_type)?;
            if let Some(source) = global_source {
                output.text(source)?;
            }
            Ok(())
        }
        _ => unreachable!("schema member dispatch is exhaustive"),
    }
}

fn write_field(
    output: &mut dyn BinaryEncodingSink,
    member: &ApplicationSchemaMember,
) -> Result<(), Denial> {
    let ApplicationSchemaMember::Field {
        entity,
        aspect,
        field,
        presence,
        scalar_family,
        canonical,
        content_format,
        value_type,
        unit,
        frame,
        writable,
        equality_queryable,
        unique,
    } = member
    else {
        unreachable!()
    };
    output.text(entity)?;
    output.text(aspect)?;
    output.text(field)?;
    write_presence(output, *presence)?;
    foundational_aspect::write_scalar_type(output, *scalar_family)?;
    output.text(value_type)?;
    super::super::wire_vocabulary::write_optional(output, unit.as_ref(), |output, unit| {
        output.text(unit)
    })?;
    if let Some(canonical) = canonical {
        canonical_value_reference::write_field_contract(output, canonical)?;
        write_optional(output, frame.as_deref(), |output, frame| output.text(frame))?;
    } else if let Some(frame) = frame {
        output.text(frame)?;
    }
    wire_vocabulary::write_bool(output, *writable)?;
    wire_vocabulary::write_bool(output, *equality_queryable)?;
    wire_vocabulary::write_bool(output, *unique)?;
    if canonical.is_some() {
        write_optional(output, content_format.as_ref(), |output, identity| {
            output.raw_bytes(identity)
        })?;
    } else if let Some(identity) = content_format {
        output.raw_bytes(identity)?;
    }
    Ok(())
}

fn write_relation(
    output: &mut dyn BinaryEncodingSink,
    member: &ApplicationSchemaMember,
) -> Result<(), Denial> {
    let ApplicationSchemaMember::Relation {
        relation,
        from,
        to,
        integrity,
    } = member
    else {
        unreachable!()
    };
    output.text(relation)?;
    output.text(from)?;
    output.text(to)?;
    if integrity == &ApplicationRelationIntegrity::same_context_unbounded_retain_dangling().into() {
        Ok(())
    } else {
        relation_integrity::write(output, integrity)
    }
}

pub(super) fn decode(
    tag: u16,
    input: &mut BinaryInput<'_>,
    budget: &mut RecordDecodeAttempt,
) -> Result<ApplicationSchemaMember, Denial> {
    Ok(match tag {
        52 => ApplicationSchemaMember::ContentFormat {
            declaration: worth_query_declaration::facade::application_schema::ApplicationContentFormatDeclaration {
                identity: input.array()?, name: input.text()?.to_owned(), version: input.u32()?, maximum_frame_bytes: input.u64()?,
            },
        },
        1 => ApplicationSchemaMember::Entity {
            entity: input.text()?.to_owned(),
        },
        2 => ApplicationSchemaMember::Aspect {
            entity: input.text()?.to_owned(),
            aspect: input.text()?.to_owned(),
            identity: AspectIdentity(input.u64()?),
            revision: AspectContractRevision(input.u64()?),
            absence: super::super::super::foundational_aspect::decode_absence(input)?,
        },
        tag if is_field_tag(tag) => ApplicationSchemaMember::Field {
            entity: input.text()?.to_owned(),
            aspect: input.text()?.to_owned(),
            field: input.text()?.to_owned(),
            presence: decode_presence(input)?,
            scalar_family: foundational_aspect::decode_scalar_type(input)?,
            value_type: input.text()?.to_owned(),
            unit: super::super::wire_vocabulary::decode_optional(input, |input| {
                Ok(input.text()?.to_owned())
            })?,
            canonical: (tag == CANONICAL_FIELD_TAG)
                .then(|| canonical_value_reference::decode_field_contract(input))
                .transpose()?,
            frame: if tag == CANONICAL_FIELD_TAG {
                decode_optional(input, |input| input.text().map(str::to_owned))?
            } else {
                matches!(tag, 25 | 54).then(|| input.text().map(str::to_owned)).transpose()?
            },
            writable: wire_vocabulary::decode_bool(input)?,
            equality_queryable: wire_vocabulary::decode_bool(input)?,
            unique: wire_vocabulary::decode_bool(input)?,
            content_format: if tag == CANONICAL_FIELD_TAG {
                decode_optional(input, |input| input.array())?
            } else {
                matches!(tag, 53 | 54).then(|| input.array()).transpose()?
            },
        },
        4 | 26 => ApplicationSchemaMember::Relation {
            relation: input.text()?.to_owned(),
            from: input.text()?.to_owned(),
            to: input.text()?.to_owned(),
            integrity: if tag == 26 {
                relation_integrity::decode(input, budget)?
            } else {
                ApplicationRelationIntegrity::same_context_unbounded_retain_dangling().into()
            },
        },
        5 | GLOBAL_SUBJECT_BINDING_TAG => ApplicationSchemaMember::PrincipalBinding {
            binding: input.text()?.to_owned(),
            mapping_entity: input.text()?.to_owned(),
            identity_aspect: input.text()?.to_owned(),
            identity_field: input.text()?.to_owned(),
            status_aspect: input.text()?.to_owned(),
            status_field: input.text()?.to_owned(),
            target_relation: input.text()?.to_owned(),
            principal_entity: input.text()?.to_owned(),
            principal_identity_aspect: input.text()?.to_owned(),
            principal_identity_field: input.text()?.to_owned(),
            principal_identity_scalar_family: foundational_aspect::decode_scalar_type(input)?,
            principal_identity_value_type: input.text()?.to_owned(),
            global_source: if tag == GLOBAL_SUBJECT_BINDING_TAG {
                Some(input.text()?.to_owned())
            } else {
                None
            },
        },
        _ => return Err(Denial::new(Kind::UnsupportedRecordVariant)),
    })
}

pub(super) use super::super::wire_vocabulary::{decode_presence, write_presence};
