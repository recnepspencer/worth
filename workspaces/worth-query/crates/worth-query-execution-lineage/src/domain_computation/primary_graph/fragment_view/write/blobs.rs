//! Attempt-owned blob writes through the installed fragment and its candidate.
use super::{CandidateEntity, FragmentDenial, View, Writing};
use worth_query_declaration::facade::{
    application_schema::fragment::Fragment, blobs::BlobFieldColumnSelector,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

impl<F: Fragment> View<'_, F, Writing<'_>> {
    /// Stages bytes and sets the selected field in the same candidate.
    pub fn stage_and_write_blob<Column: BlobFieldColumnSelector>(
        &mut self,
        target: &CandidateEntity<Column::Entity>,
        field: Column,
        bytes: &[u8],
    ) -> Result<(), FragmentDenial> {
        let column = field.blob_column();
        let definition =
            self.definition
                .selected_column(column)
                .ok_or(FragmentDenial::MemberNotInstalled {
                    entity: column.entity(),
                    member: column.aspect(),
                })?;
        if target.erased.created_effect.is_none() && !definition.writable() {
            return Err(FragmentDenial::ReadOnly {
                path: definition.path().to_owned(),
            });
        }
        let scope = self.access.content.ok_or_else(|| {
            WorthQueryApplicationAttemptDenial::new(
                WorthQueryApplicationAttemptDenialKind::StagedBlobUnavailable,
                "Blob staging requires an admitted action or producer handler.",
            )
        })?;
        self.access
            .port
            .stage_blob(&target.erased, column, bytes, &scope.execution)
    }
}
