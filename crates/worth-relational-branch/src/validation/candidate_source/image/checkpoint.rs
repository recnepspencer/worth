//! Checkpoint material follows the immutable managed Source root.
use std::{any::Any, sync::Arc};

use worth_execution::ExecutionRequest;

use super::{ManagedIndexBranchImage, ManagedIndexPublishedSourceRoot, Payload};
use crate::history::data::{BranchId, CommitId};
use crate::schema::data::SchemaVersionId;
use crate::visibility::materialization::read_records::reader::positioned_snapshot::PositionedRelationalSnapshot;

/// A provider receives descriptive Native coordinates for sealing its derived
/// payload. Neither these coordinates nor the encoded result grant a Source read.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagedIndexCheckpointPosition {
    pub branch: BranchId,
    pub commit: CommitId,
    pub version: u64,
    pub schema: SchemaVersionId,
    pub branch_incarnation: u64,
    pub branch_lineage: [u8; 32],
}

type Encode = dyn Fn(
        &ExecutionRequest<'_, '_>,
        &ManagedIndexCheckpointPosition,
    ) -> Result<Option<ManagedIndexCheckpointContents>, String>
    + Send
    + Sync;

/// Holds the provider's original runtime backing and its checkpoint encoder.
pub struct CheckpointableManagedIndexSource {
    runtime: Payload,
    encode: Box<Encode>,
}

impl CheckpointableManagedIndexSource {
    pub fn retain(
        runtime: Payload,
        encode: impl Fn(
                &ExecutionRequest<'_, '_>,
                &ManagedIndexCheckpointPosition,
            ) -> Result<Option<ManagedIndexCheckpointContents>, String>
            + Send
            + Sync
            + 'static,
    ) -> Payload {
        Arc::new(Self {
            runtime,
            encode: Box::new(encode),
        })
    }

    pub fn runtime(payload: &(dyn Any + Send + Sync)) -> &(dyn Any + Send + Sync) {
        payload
            .downcast_ref::<Self>()
            .map_or(payload, |source| source.runtime.as_ref())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ManagedIndexCheckpointArtifact {
    pub position: ManagedIndexCheckpointPosition,
    pub scope: super::EntityId,
    pub program: [u8; 32],
    pub contents: ManagedIndexCheckpointContents,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ManagedIndexCheckpointContents {
    #[serde(with = "worth_relational_contracts::internal_port::durability::binary_payload")]
    pub postings: Vec<u8>,
    pub inline_rows: Option<Vec<ManagedIndexCheckpointInlineRow>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ManagedIndexCheckpointInlineRow {
    pub entity: super::EntityId,
    pub fields: Vec<(String, worth_foundational::facade::AspectValue)>,
}

pub struct AdmittedManagedIndexCheckpoint {
    artifact: Arc<ManagedIndexCheckpointArtifact>,
    selected: PositionedRelationalSnapshot,
}

pub trait AdmittedManagedIndexCheckpointOwnerPort {
    fn readmitted(
        artifact: Arc<ManagedIndexCheckpointArtifact>,
        selected: PositionedRelationalSnapshot,
    ) -> Self;
}

impl AdmittedManagedIndexCheckpointOwnerPort for AdmittedManagedIndexCheckpoint {
    fn readmitted(
        artifact: Arc<ManagedIndexCheckpointArtifact>,
        selected: PositionedRelationalSnapshot,
    ) -> Self {
        Self { artifact, selected }
    }
}

impl AdmittedManagedIndexCheckpoint {
    pub fn artifact(&self) -> &ManagedIndexCheckpointArtifact {
        &self.artifact
    }

    pub fn selected(&self) -> &PositionedRelationalSnapshot {
        &self.selected
    }
}

pub enum ManagedIndexCheckpointLoad {
    Missing,
    Damaged,
    Present(AdmittedManagedIndexCheckpoint),
}

impl ManagedIndexCheckpointLoad {
    pub fn artifact(&self) -> Option<&ManagedIndexCheckpointArtifact> {
        match self {
            Self::Present(admitted) => Some(admitted.artifact()),
            Self::Missing | Self::Damaged => None,
        }
    }
}

impl ManagedIndexPublishedSourceRoot {
    pub(super) fn checkpoint(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        position: &ManagedIndexCheckpointPosition,
    ) -> Result<Option<ManagedIndexCheckpointArtifact>, String> {
        let Some(source) = self
            .payload()
            .and_then(|payload| payload.downcast_ref::<CheckpointableManagedIndexSource>())
        else {
            return Ok(None);
        };
        let Some(contents) = (source.encode)(execution, position)? else {
            return Ok(None);
        };
        let program = self
            .association
            .program
            .catalog_commitment(execution)
            .map_err(|_| "managed Source program commitment failed".to_owned())?;
        Ok(Some(ManagedIndexCheckpointArtifact {
            position: position.clone(),
            scope: self.association.scope,
            program,
            contents,
        }))
    }
}

impl ManagedIndexBranchImage {
    /// Hands each root's checkpoint artifact to `visit` as soon as its
    /// provider encodes it, so a caller can persist and drop one artifact
    /// before the next is encoded. A provider refusal becomes `encoding`.
    pub fn visit_checkpoint_artifacts<E>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        position: &ManagedIndexCheckpointPosition,
        encoding: impl Fn(String) -> E,
        mut visit: impl FnMut(ManagedIndexCheckpointArtifact) -> Result<(), E>,
    ) -> Result<(), E> {
        let roots = self.directory().clone();
        for root in roots.values() {
            if let Some(artifact) = root.checkpoint(execution, position).map_err(&encoding)? {
                visit(artifact)?;
            }
        }
        Ok(())
    }
}
