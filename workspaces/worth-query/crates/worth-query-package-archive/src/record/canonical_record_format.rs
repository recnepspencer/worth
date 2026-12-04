//! Archive representation of a domain record's canonical format declaration.
use crate::binary_encoding::BinaryEncodingSink;
use crate::binary_input::BinaryInput;
use crate::denial::{
    WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
};
use worth_foundational::facade::{
    BoundaryProtocolIdentity, BoundaryProtocolVersion, CanonicalRecordFormat,
};

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    format: &CanonicalRecordFormat,
) -> Result<(), Denial> {
    output.text(format.record.as_str())?;
    output.u32(format.version.get())
}

pub(super) fn decode(input: &mut BinaryInput<'_>) -> Result<CanonicalRecordFormat, Denial> {
    let record = BoundaryProtocolIdentity::parse(input.text()?)
        .map_err(|_| Denial::new(Kind::InvalidRecordShape))?;
    let version = BoundaryProtocolVersion::try_new(input.u32()?)
        .map_err(|_| Denial::new(Kind::InvalidRecordShape))?;
    Ok(CanonicalRecordFormat { record, version })
}
