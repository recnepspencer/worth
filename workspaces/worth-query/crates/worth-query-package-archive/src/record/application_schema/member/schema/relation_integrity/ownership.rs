//! The owned child-key record of one single-owner relation.
use crate::record::application_schema::wire_vocabulary::{decode_bool, write_bool};
use crate::{
    binary_encoding::BinaryEncodingSink, binary_input::BinaryInput,
    denial::WorthQueryPackageArchiveDenial as Denial,
};
use worth_query_declaration::facade::application_schema::ApplicationRelationOwnershipRecord;

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    owned: &ApplicationRelationOwnershipRecord,
) -> Result<(), Denial> {
    output.text(&owned.child)?;
    output.text(&owned.aspect)?;
    output.text(&owned.field)?;
    write_bool(output, owned.cascade_delete)
}

pub(super) fn decode(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationRelationOwnershipRecord, Denial> {
    Ok(ApplicationRelationOwnershipRecord {
        child: input.text()?.to_owned(),
        aspect: input.text()?.to_owned(),
        field: input.text()?.to_owned(),
        cascade_delete: decode_bool(input)?,
    })
}
