//! The reachability-closure declaration of one recursive relation.
use crate::{
    binary_encoding::BinaryEncodingSink, binary_input::BinaryInput,
    denial::WorthQueryPackageArchiveDenial as Denial,
};
use worth_query_declaration::facade::application_schema::ApplicationRelationRecursionRecord;

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    closure: &ApplicationRelationRecursionRecord,
) -> Result<(), Denial> {
    output.text(&closure.index)?;
    output.u32(closure.max_depth)?;
    output.u64(closure.max_pairs)
}

pub(super) fn decode(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationRelationRecursionRecord, Denial> {
    Ok(ApplicationRelationRecursionRecord {
        index: input.text()?.to_owned(),
        max_depth: input.u32()?,
        max_pairs: input.u64()?,
    })
}
