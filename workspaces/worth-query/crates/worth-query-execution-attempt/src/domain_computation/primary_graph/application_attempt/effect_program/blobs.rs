//! Candidate-branded, linear attachment of one principal-owned staging.
use std::collections::BTreeMap;
use std::sync::Arc;

pub type AuthoredBlobStagings = BTreeMap<[u8; 32], AuthoredBlobStaging>;

pub enum AuthoredBlobStaging {
    Upload(StagedBlobId),
    Attempt(AttemptStagingGuard),
}

/// Prepared record content and staged objects carried with authored effects.
#[derive(Default)]
pub(crate) struct EffectProgramAttachments {
    pub(crate) content: worth_relational::facade::content::RelationalContentAttachments,
    pub(crate) blob_stagings: AuthoredBlobStagings,
}
use super::core::Target;
use crate::domain_computation::primary_graph::application_attempt::fact::{
    WorthQueryApplicationFactKey as Key, WorthQueryApplicationObservedFact as Fact,
};
use worth_query_declaration::facade::application_schema::ApplicationReadableScalarValueBinding as _;
use worth_query_declaration::facade::blobs::{BlobFieldBinding, BlobFieldColumnSelector};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;
use worth_relational::facade::transactions::EntityReference;
use worth_runtime_world::facade::{AttemptBlobStaging, AttemptStagingGuard, StagedBlobId};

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
    pub fn install_attempt_blob_staging(&mut self, staging: Option<AttemptBlobStaging>) {
        self.authoring.attempt_blob_staging = staging;
    }

    #[doc(hidden)]
    pub fn stage_blob<Column: BlobFieldColumnSelector>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<S, Column::Entity>,
        column: Column,
        bytes: &[u8],
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.stage_blob_at(target.borrowed(), column.blob_column(), bytes, execution)
    }

    pub(super) fn stage_blob_at(
        &mut self,
        target: Target<'_>,
        column: worth_query_declaration::facade::application_schema::fragment::ColumnIdentity,
        bytes: &[u8],
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        use worth_foundational::Sha256Digest;
        use worth_query_declaration::facade::application_schema::ApplicationScalarValueBinding as _;
        self.refuse_savepoint_effect("blob staging")?;
        self.native_effects().validate_blob_target(target, column)?;
        let staging = self
            .authoring
            .attempt_blob_staging
            .as_ref()
            .ok_or_else(|| {
                WorthQueryApplicationAttemptDenial::new(
                    WorthQueryApplicationAttemptDenialKind::StagedBlobUnavailable,
                    "Acquire the branch StageBlob ability to stage a blob in an action.",
                )
            })?;
        let mut hash = Sha256Digest::default();
        for chunk in bytes.chunks(256 * 1024) {
            execution.consult().map_err(|_| unavailable())?;
            hash.update(chunk);
        }
        let digest = hash.finish();
        let byte_len = bytes.len() as u64;
        let locus = column.locus();
        let prior = self
            .authoring
            .attempt_blobs
            .iter()
            .position(|prior| prior.target == *target.reference && prior.column == locus);
        if let Some(index) = prior {
            if self.authoring.attempt_blobs[index].content == (digest, byte_len) {
                return Ok(());
            }
        } else if let Some(observation) = self.observe_blob(target, column, execution)? {
            let identical = match &observation {
                Fact::Field { value, .. } => {
                    let field = BlobFieldBinding::decode(value).map_err(|_| unavailable())?;
                    field.digest() == digest && field.byte_len() == byte_len
                }
                _ => false,
            };
            // A no-op still depends on the pinned value. Carry it into commit
            // comparison so a concurrent edit cannot silently invalidate it.
            if identical || staging.is_producer() {
                self.read_set
                    .append_completed_facts([observation], execution.allocation_policy())?;
            }
            if identical {
                return Ok(());
            }
        }
        let staging = self
            .authoring
            .attempt_blob_staging
            .as_ref()
            .expect("admitted blob staging");
        let lease = staging.stage(digest, bytes, execution).map_err(|denial| {
            WorthQueryApplicationAttemptDenial::new(
                WorthQueryApplicationAttemptDenialKind::StagedBlobUnavailable,
                format!("Blob staging failed ({denial:?}). Check the Home staging quota."),
            )
        })?;
        let marker = lease.id().object_bytes();
        let value = BlobFieldBinding::encode(&BlobFieldBinding::describe(marker, [0; 32], 0))
            .map_err(|_| unavailable())?;
        self.native_effects().write_blob(target, column, value)?;
        if let Some(index) = prior {
            let prior = self.authoring.attempt_blobs.swap_remove(index);
            self.authoring.blob_stagings.remove(&prior.marker);
        }
        self.authoring.attempt_blobs.push(AuthoredBlobField {
            target: target.reference.clone(),
            column: locus,
            marker,
            content: (digest, byte_len),
        });
        self.authoring
            .blob_stagings
            .insert(marker, AuthoredBlobStaging::Attempt(lease));
        Ok(())
    }

    fn observe_blob(
        &self,
        target: Target<'_>,
        column: worth_query_declaration::facade::application_schema::fragment::ColumnIdentity,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Option<Fact>, WorthQueryApplicationAttemptDenial> {
        use crate::domain_computation::primary_graph::application_attempt::read_set::fact_observation::{
            observe_applied_fact, observe_fact,
        };
        let EntityReference::Existing(entity_id) = target.reference else {
            return Ok(None);
        };
        let layout = &self.authoring.layout;
        let locator =
            super::core::field_locator(layout, column.entity(), column.aspect(), column.field())?;
        let key = Key::Field {
            entity: column.entity().to_owned(),
            entity_id: *entity_id,
            locator,
        };
        let lease = &self.read_set.lease;
        if let Some(pin) = lease.applied_projection() {
            observe_applied_fact(execution, layout, &key, pin).map(Some)
        } else {
            lease
                .handle()
                .with_query_runtime(execution, |runtime, _| {
                    observe_fact(execution, runtime, lease.snapshot(), layout, &key)
                })
                .map(Some)
        }
    }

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
            .insert(object, AuthoredBlobStaging::Upload(pending.staged_id));
        Ok(())
    }
}

fn unavailable() -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(
        WorthQueryApplicationAttemptDenialKind::StagedBlobUnavailable,
        "The staged blob is unavailable.",
    )
}

pub(super) struct AuthoredBlobField {
    target: worth_relational::facade::transactions::EntityReference,
    column: worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus,
    marker: [u8; 32],
    content: ([u8; 32], u64),
}
