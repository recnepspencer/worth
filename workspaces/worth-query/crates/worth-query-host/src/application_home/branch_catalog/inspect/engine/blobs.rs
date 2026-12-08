use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::{
    application_schema::fragment::ColumnIdentity, blobs::BlobField,
};
use worth_query_execution::facade::application_home_integration::inspect_blob_field;

use super::{InspectDenial, InstallableProgram, WorthQuerySessionSnapshot};

pub(crate) fn disclosed_blob_field<P: InstallableProgram>(
    snapshot: &WorthQuerySessionSnapshot<'_, '_, P::Schema, P>,
    column: ColumnIdentity,
    key_column: ColumnIdentity,
    key: &AspectValue,
) -> Result<BlobField, InspectDenial> {
    super::inspecting(snapshot, |inspector| {
        let found = inspect_blob_field(
            inspector.selected,
            inspector.operation.execution,
            &inspector.inspection,
            column,
            key_column,
            key,
        )
        .map_err(|_| InspectDenial::Unavailable)?;
        let (target, value) = found.ok_or(InspectDenial::Unavailable)?;
        if inspector.shows(&target) {
            Ok(value)
        } else {
            Err(InspectDenial::Unavailable)
        }
    })
}
