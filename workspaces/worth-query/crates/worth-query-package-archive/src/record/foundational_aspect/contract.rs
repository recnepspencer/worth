//! Current record protocol carries whole contract laws without Required reconstruction.
use super::*;

const STRUCT: u16 = 2;
const STRUCT_WITH_CODECS: u16 = 5;
const STRUCT_WITH_RECORD_CODECS: u16 = 6;
use worth_foundational::facade::{
    aspects, AspectEquivalenceBasis as Equivalence, AspectMaskContract, OpaqueAspectType,
    ReferenceAspectType,
};

pub(in super::super) fn write_aspect_contract(
    output: &mut dyn BinaryEncodingSink,
    contract: &AspectContract,
) -> Result<(), Denial> {
    output.text(contract.key().as_str())?;
    output.u64(contract.identity().0)?;
    output.u64(contract.revision().0)?;
    write_absence(output, contract.absence())?;
    output.u16(evolution_tag(contract.evolution()))?;
    output.u16(match contract.equivalence() {
        Equivalence::ExactCanonicalValue => 1,
        Equivalence::DeclaredStructFields => 2,
        Equivalence::OpaqueIdentity => 3,
        Equivalence::ReferenceIdentity => 4,
        Equivalence::ContentIdentity => 5,
    })?;
    let masks = contract.masks();
    output.u16(if masks == &AspectMaskContract::scalar() {
        1
    } else if masks == &AspectMaskContract::opaque_diagnostic_only() {
        2
    } else {
        return Err(Denial::new(Kind::UnsupportedRecordVariant));
    })?;
    match contract.shape() {
        AspectShape::Scalar(value) => {
            output.u16(1)?;
            write_scalar_type(output, *value)
        }
        AspectShape::Struct(shape) => {
            let carries_codecs = shape.fields().iter().any(|field| field.codec().is_some());
            let carries_record_formats = shape
                .fields()
                .iter()
                .any(|field| field.record_format().is_some());
            output.u16(if carries_record_formats {
                STRUCT_WITH_RECORD_CODECS
            } else if carries_codecs {
                STRUCT_WITH_CODECS
            } else {
                STRUCT
            })?;
            write_sequence(output, shape.fields(), |output, field| {
                write_field_declaration(output, field)?;
                if carries_codecs {
                    wire_vocabulary::write_optional(
                        output,
                        field.codec().as_ref(),
                        |output, codec| output.raw_bytes(codec.bytes()),
                    )?;
                }
                if carries_record_formats {
                    wire_vocabulary::write_optional(
                        output,
                        field.record_format(),
                        super::super::canonical_record_format::write,
                    )?;
                }
                Ok(())
            })
        }
        AspectShape::Opaque(OpaqueAspectType::Token) => output.u16(3),
        AspectShape::Reference(ReferenceAspectType::Entity) => output.u16(4),
    }
}

pub(in super::super) fn decode_aspect_contract(
    input: &mut BinaryInput<'_>,
    budget: &mut RecordDecodeAttempt,
) -> Result<AspectContract, Denial> {
    let key = AspectKey::new(input.text()?.to_owned())
        .ok_or_else(|| Denial::new(Kind::InvalidRecordShape))?;
    let identity = AspectIdentity(input.u64()?);
    let revision = AspectContractRevision(input.u64()?);
    let absence = decode_absence(input)?;
    let evolution = evolution_from_tag(input.u16()?)?;
    let equivalence = match input.u16()? {
        1 => Equivalence::ExactCanonicalValue,
        2 => Equivalence::DeclaredStructFields,
        3 => Equivalence::OpaqueIdentity,
        4 => Equivalence::ReferenceIdentity,
        5 => Equivalence::ContentIdentity,
        _ => return Err(Denial::new(Kind::UnsupportedRecordVariant)),
    };
    let masks = match input.u16()? {
        1 => AspectMaskContract::scalar(),
        2 => AspectMaskContract::opaque_diagnostic_only(),
        _ => return Err(Denial::new(Kind::UnsupportedRecordVariant)),
    };
    let tag = input.u16()?;
    let builder = aspects()
        .contract()
        .for_key(key.clone())
        .identified_by(identity)
        .at_revision(revision);
    Ok(match tag {
        1 => builder.scalar_with(
            decode_scalar_type(input)?,
            masks,
            absence,
            equivalence,
            evolution,
        ),
        STRUCT | STRUCT_WITH_CODECS | STRUCT_WITH_RECORD_CODECS => {
            let carries_codecs = tag != STRUCT;
            let carries_record_formats = tag == STRUCT_WITH_RECORD_CODECS;
            let fields = decode_sequence(input, budget, 12, |input, _| {
                let field = decode_field_declaration(input, carries_codecs)?;
                if carries_record_formats {
                    let format = wire_vocabulary::decode_optional(
                        input,
                        super::super::canonical_record_format::decode,
                    )?;
                    if let Some(format) = format {
                        let codec = field
                            .codec()
                            .ok_or_else(|| Denial::new(Kind::InvalidRecordShape))?;
                        return Ok(field.with_record_codec(codec, format));
                    }
                }
                Ok(field)
            })?;
            if carries_record_formats && fields.iter().all(|field| field.record_format().is_none())
            {
                return Err(Denial::new(Kind::InvalidRecordShape));
            }
            if carries_codecs && fields.iter().all(|field| field.codec().is_none()) {
                return Err(Denial::new(Kind::InvalidRecordShape));
            }
            require_canonical_sequence_by(&fields, |field| field.key())?;
            let shape = StructAspectShape::new(fields)
                .ok_or_else(|| Denial::new(Kind::InvalidRecordShape))?;
            builder.struct_with(shape, masks, absence, equivalence, evolution)
        }
        3 => builder
            .opaque_with(
                OpaqueAspectType::Token,
                masks,
                absence,
                equivalence,
                evolution,
            )
            .map_err(|_| Denial::new(Kind::InvalidRecordShape))?,
        4 => builder.reference_with(
            ReferenceAspectType::Entity,
            masks,
            absence,
            equivalence,
            evolution,
        ),
        _ => return Err(Denial::new(Kind::UnsupportedRecordVariant)),
    })
}
