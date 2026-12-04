//! Opaque, complete description compared with the installed typed codec.
use super::wire_vocabulary::{decode_optional, write_optional};
use crate::denial::{
    WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
};
use crate::record::application_schema::wire_vocabulary;
use crate::{binary_encoding::BinaryEncodingSink, binary_input::BinaryInput};
use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_schema::{
    ApplicationCanonicalValueContract, ApplicationCanonicalValueReference,
    ApplicationCanonicalValueReferenceParts, ValueShape,
};

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    reference: &ApplicationCanonicalValueReference,
) -> Result<(), Denial> {
    let parts = reference.parts();
    output.text(&parts.protocol)?;
    if let Some(format) = &parts.record_format {
        super::super::canonical_record_format::write(output, format)?;
    }
    output.text(&parts.shape)?;
    for maximum in [
        parts.maximum_wire_bytes,
        parts.maximum_string_bytes,
        parts.maximum_sequence_length,
        parts.maximum_depth,
    ] {
        write_optional(output, maximum.as_ref(), |output, value| output.u64(*value))?;
    }
    wire_vocabulary::write_bool(output, parts.supports_admission)
}

pub(super) fn decode(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationCanonicalValueReference, Denial> {
    // RecordDecodeAttempt admits this complete frame's logical bytes before
    // BinaryInput is created. Shape text remains opaque: no grammar walk occurs.
    let protocol = input.text()?.to_owned();
    let record_format = (protocol == ApplicationCanonicalValueReference::NATIVE_DOCUMENT_PROTOCOL)
        .then(|| super::super::canonical_record_format::decode(input))
        .transpose()?;
    Ok(ApplicationCanonicalValueReference::from_untrusted_parts(
        ARCHIVE_DECODE,
        ApplicationCanonicalValueReferenceParts {
            protocol,
            record_format,
            shape: input.text()?.to_owned(),
            maximum_wire_bytes: decode_optional(input, |input| input.u64())?,
            maximum_string_bytes: decode_optional(input, |input| input.u64())?,
            maximum_sequence_length: decode_optional(input, |input| input.u64())?,
            maximum_depth: decode_optional(input, |input| input.u64())?,
            supports_admission: wire_vocabulary::decode_bool(input)?,
        },
    ))
}

pub(super) fn write_field_contract(
    output: &mut dyn BinaryEncodingSink,
    contract: &ApplicationCanonicalValueContract,
) -> Result<(), Denial> {
    let reference = contract.portable_reference();
    // The canonical JSON reader has a finite nesting limit. Apply the same
    // limit while encoding a field so we never produce an unreadable record.
    serde_json::from_str::<ValueShape>(&reference.parts().shape)
        .map_err(|_| Denial::new(Kind::NestingDepthBudgetExceeded))?;
    write(output, &reference)
}

pub(super) fn decode_field_contract(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationCanonicalValueContract, Denial> {
    ApplicationCanonicalValueContract::from_archive_reference(ARCHIVE_DECODE, &decode(input)?)
        .ok_or_else(|| Denial::new(Kind::InvalidRecordShape))
}
