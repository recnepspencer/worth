//! One explicit relation-owned aspect, never an entity-field wire alias.
use super::super::canonical_value_reference;
use crate::denial::{
    WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
};
use crate::record::application_schema::wire_vocabulary;
use crate::record::application_schema::wire_vocabulary::{
    decode_optional, decode_presence, write_optional, write_presence,
};
use crate::record::sequence::{decode_sequence, write_sequence};
use crate::record::{decode_budget::RecordDecodeAttempt, foundational_aspect};
use crate::{binary_encoding::BinaryEncodingSink, binary_input::BinaryInput};
use worth_foundational::facade::{AspectContractRevision, AspectIdentity};
use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_schema::{
    ApplicationRelationFieldDefinition, ErasedApplicationRelationAspectDefinition,
    WorthQueryPortableRelationAspectParts,
};

pub(super) fn require_shape(
    definition: &ErasedApplicationRelationAspectDefinition,
) -> Result<(), Denial> {
    definition
        .validate()
        .map_err(|_| Denial::new(Kind::InvalidRecordShape))
}

pub(super) const LEGACY_TAG: u16 = 37;
pub(super) const INDEXED_TAG: u16 = 61;
pub(super) const CANONICAL_TAG: u16 = 63;

pub(super) fn tag(definition: &ErasedApplicationRelationAspectDefinition) -> u16 {
    let fields = &definition.parts().fields;
    if fields.iter().any(|field| field.canonical.is_some()) {
        CANONICAL_TAG
    } else if fields.iter().any(|field| field.equality_queryable) {
        INDEXED_TAG
    } else {
        LEGACY_TAG
    }
}

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    definition: &ErasedApplicationRelationAspectDefinition,
) -> Result<(), Denial> {
    require_shape(definition)?;
    let parts = definition.parts();
    let tag = tag(definition);
    for name in [&parts.relation, &parts.from, &parts.to, &parts.aspect] {
        output.text(name)?;
    }
    output.u64(parts.identity.0)?;
    output.u64(parts.revision.0)?;
    foundational_aspect::write_absence(output, parts.absence)?;
    write_sequence(output, &parts.fields, |output, field| {
        output.text(&field.field)?;
        write_presence(output, field.presence)?;
        foundational_aspect::write_scalar_type(output, field.scalar_family)?;
        output.text(&field.value_type)?;
        write_optional(output, field.unit.as_ref(), |output, value| {
            output.text(value)
        })?;
        write_optional(output, field.frame.as_ref(), |output, value| {
            output.text(value)
        })?;
        wire_vocabulary::write_bool(output, field.writable)?;
        if tag != LEGACY_TAG {
            wire_vocabulary::write_bool(output, field.equality_queryable)?;
        }
        if tag == CANONICAL_TAG {
            write_optional(
                output,
                field.canonical.as_ref(),
                canonical_value_reference::write_field_contract,
            )?;
        }
        Ok(())
    })
}

pub(super) fn decode(
    tag: u16,
    input: &mut BinaryInput<'_>,
    budget: &mut RecordDecodeAttempt,
) -> Result<ErasedApplicationRelationAspectDefinition, Denial> {
    let relation = input.text()?.to_owned();
    let from = input.text()?.to_owned();
    let to = input.text()?.to_owned();
    let aspect = input.text()?.to_owned();
    let identity = AspectIdentity(input.u64()?);
    let revision = AspectContractRevision(input.u64()?);
    let absence = foundational_aspect::decode_absence(input)?;
    let fields = decode_sequence(input, budget, 14, |input, _| {
        Ok(ApplicationRelationFieldDefinition {
            field: input.text()?.to_owned(),
            presence: decode_presence(input)?,
            scalar_family: foundational_aspect::decode_scalar_type(input)?,
            value_type: input.text()?.to_owned(),
            unit: decode_optional(input, |input| Ok(input.text()?.to_owned()))?,
            frame: decode_optional(input, |input| Ok(input.text()?.to_owned()))?,
            writable: wire_vocabulary::decode_bool(input)?,
            equality_queryable: tag != LEGACY_TAG && wire_vocabulary::decode_bool(input)?,
            canonical: if tag == CANONICAL_TAG {
                decode_optional(input, canonical_value_reference::decode_field_contract)?
            } else {
                None
            },
        })
    })?;
    let definition = ErasedApplicationRelationAspectDefinition::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableRelationAspectParts {
            relation,
            from,
            to,
            aspect,
            identity,
            revision,
            absence,
            fields,
        },
    );
    if self::tag(&definition) != tag {
        return Err(Denial::new(Kind::InvalidRecordShape));
    }
    definition
        .validate()
        .map_err(|_| Denial::new(Kind::InvalidRecordShape))?;
    Ok(definition)
}
