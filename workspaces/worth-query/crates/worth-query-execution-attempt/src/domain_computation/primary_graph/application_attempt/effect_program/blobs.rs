//! Candidate-branded, linear attachment of one principal-owned staging.
use std::collections::BTreeMap;
use std::sync::Arc;

pub(crate) type AuthoredBlobStagings = BTreeMap<[u8; 32], StagedBlobId>;

/// Prepared record content and staged objects carried with authored effects.
#[derive(Default)]
pub(crate) struct EffectProgramAttachments {
    pub(crate) content: worth_relational::facade::content::RelationalContentAttachments,
    pub(crate) blob_stagings: AuthoredBlobStagings,
}
use worth_query_declaration::facade::blobs::{BlobFieldBinding, BlobFieldColumnSelector};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;
use worth_runtime_world::facade::StagedBlobId;

use super::{
    EffectEntityBorrowedExt, WorthQueryApplicationEffectEntity,
    WorthQueryApplicationEffectProgramBuilder,
};

/// An authorized staging selected for one column of this candidate.
#[must_use = "write this pending attachment to the candidate before publishing"]
pub struct PendingBlobAttachment<Column> {
    column: Column,
    staged_id: StagedBlobId,
    candidate: Arc<()>,
}

impl<S, O, I, Scope> WorthQueryApplicationEffectProgramBuilder<S, O, I, Scope> {
    #[doc(hidden)]
    pub fn attach_staged_blob<Column: BlobFieldColumnSelector>(
        &self,
        staged_id: StagedBlobId,
        column: Column,
    ) -> Result<PendingBlobAttachment<Column>, WorthQueryApplicationAttemptDenial> {
        Ok(PendingBlobAttachment {
            column,
            staged_id,
            candidate: Arc::clone(&self.authoring.program),
        })
    }

    #[doc(hidden)]
    pub fn write_blob_attachment<Column: BlobFieldColumnSelector>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<S, Column::Entity>,
        pending: PendingBlobAttachment<Column>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        if !Arc::ptr_eq(&pending.candidate, &self.authoring.program) {
            return Err(unavailable());
        }
        use worth_query_declaration::facade::application_schema::ApplicationScalarValueBinding as _;
        let object = pending.staged_id.object_bytes();
        let value = BlobFieldBinding::encode(&BlobFieldBinding::describe(object, [0; 32], 0))
            .map_err(|_| unavailable())?;
        self.native_effects()
            .write_blob(target.borrowed(), pending.column.blob_column(), value)?;
        self.authoring
            .blob_stagings
            .insert(object, pending.staged_id);
        Ok(())
    }
}

fn unavailable() -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(
        WorthQueryApplicationAttemptDenialKind::StagedBlobUnavailable,
        "The staged blob is unavailable.",
    )
}
