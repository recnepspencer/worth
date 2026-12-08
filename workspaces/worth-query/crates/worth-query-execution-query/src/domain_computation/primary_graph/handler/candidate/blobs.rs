use super::{ApplicationMutationBinding, ApplicationSchema, CandidateWriter};
use super::{WorthQueryApplicationAttemptDenial, WorthQueryApplicationEffectEntity};
use worth_query_declaration::facade::blobs::BlobFieldColumnSelector;
use worth_query_execution_attempt::facade::blobs::PendingBlobAttachment;
use worth_runtime_world::facade::StagedBlobId;

impl<S: ApplicationSchema, B: ApplicationMutationBinding<S>> CandidateWriter<'_, S, B> {
    /// Stages bytes under this attempt's custody and writes the selected column.
    /// Equal content at the candidate's basis leaves the column untouched.
    pub fn stage_and_write_blob<Column: BlobFieldColumnSelector>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<S, Column::Entity>,
        field: Column,
        bytes: &[u8],
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.candidate.stage_blob(target, field, bytes, &self.execution)
    }

    /// Selects one unexpired staging owned by the admitted action principal.
    /// A keyed retry resolves its original receipt before the handler runs.
    pub fn attach_staged_blob<Column: BlobFieldColumnSelector>(
        &mut self,
        staged_id: StagedBlobId,
        field: Column,
    ) -> Result<PendingBlobAttachment<Column>, WorthQueryApplicationAttemptDenial> {
        self.candidate.attach_staged_blob(staged_id, field)
    }

    /// Initializes or replaces this candidate's selected relational blob field.
    pub fn write_blob<Column: BlobFieldColumnSelector>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<S, Column::Entity>,
        pending: PendingBlobAttachment<Column>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.candidate.write_blob_attachment(target, pending)
    }
}
