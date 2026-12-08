//! Read and capture the two opaque application sections of the Home manifest.
use super::{ApplicationQueryJournal, QueryJournalStreamId};
use crate::{ApplicationHomeCheckpointDenial, EncodedHomeFrame};
use worth_execution::{report::Reportable, ExecutionRequest};
use worth_runtime_world::facade::PreparedWorldCheckpoint;

#[derive(Clone)]
pub(super) enum CheckpointSource {
    Empty,
    Selected(crate::checkpoint::SelectedHomeSource),
    Released,
}

/// Application-owned captures included in one Store checkpoint transaction.
pub trait ApplicationJournalCheckpoints: Send + Sync {
    fn capture_forks(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<EncodedHomeFrame, Box<dyn Reportable + Send + Sync>>;

    fn capture_branch_custody(
        &self,
        world: &PreparedWorldCheckpoint,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<EncodedHomeFrame, Box<dyn Reportable + Send + Sync>>;
}

impl ApplicationQueryJournal {
    /// Visit this stream's bytes in the checkpoint originally selected on open.
    pub fn with_selected_checkpoint<T>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        visit: impl FnOnce(Option<&[u8]>) -> T,
    ) -> Result<T, ApplicationHomeCheckpointDenial> {
        use ApplicationHomeCheckpointDenial as Denial;
        if !matches!(
            self.stream,
            QueryJournalStreamId::Forks | QueryJournalStreamId::BranchCustody
        ) {
            return Err(Denial::WorldSectionRequired);
        }
        let serving = self
            .serving
            .upgrade()
            .ok_or(Denial::HomePreparationIncomplete)?;
        let source = self
            .checkpoint_source
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let source = match source {
            CheckpointSource::Empty => {
                request.consult().map_err(Denial::Execution)?;
                return Ok(visit(None));
            }
            CheckpointSource::Selected(source) => source,
            CheckpointSource::Released => return Err(Denial::WorldSectionRequired),
        };
        let selected = source.selected(&serving, request)?;
        let bytes = match self.stream {
            QueryJournalStreamId::Forks => selected.as_ref().map(|manifest| manifest.forks()),
            QueryJournalStreamId::BranchCustody => {
                selected.as_ref().map(|manifest| manifest.branch_custody())
            }
            _ => return Err(Denial::WorldSectionRequired),
        };
        Ok(visit(bytes.filter(|section| !section.is_empty())))
    }

    pub(crate) fn release_checkpoint_source(&self) {
        *self
            .checkpoint_source
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = CheckpointSource::Released;
    }
}
