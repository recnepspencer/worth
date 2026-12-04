//! Carry original World evidence across unchanged protected Home cuts.
use super::{Arc, WorldCheckpointImage, WorldDurableMediumBinding, WorldProgramActivationHistory};
use crate::durability::WorldReadmissionDenial as Denial;
use worth_execution::ExecutionRequest;
use worth_foundational::{facade::WorldDurableJournal, Sha256Digest};

use super::super::{WorldCheckpointReadSource, WorldCheckpointReadView};

impl WorldProgramActivationHistory {
    pub(in crate::durability::checkpoint) fn capture(
        binding: Arc<WorldDurableMediumBinding>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Denial> {
        let source = binding
            .capture_checkpoint_source(request)
            .map_err(Denial::Medium)?;
        let view = source.read(request).map_err(Denial::Medium)?;
        let selected_digest = selected_digest(&view, request)?;
        Self::from_cut(binding, source, view, selected_digest, request)
    }

    /// Refresh after cold custody settlement. Reuse the admitted tables when
    /// the same Home selects the same World section and journal tips.
    pub fn refresh(self, request: &ExecutionRequest<'_, '_>) -> Result<Self, Denial> {
        let source = self
            .binding
            .capture_checkpoint_source(request)
            .map_err(Denial::Medium)?;
        let view = source.read(request).map_err(Denial::Medium)?;
        let selected_digest = selected_digest(&view, request)?;
        if selected_digest == self.selected_digest
            && self.same_tips(source.as_ref(), &view, request)?
        {
            return Ok(Self {
                _source: source,
                ..self
            });
        }
        Self::from_cut(self.binding, source, view, selected_digest, request)
    }

    fn from_cut(
        binding: Arc<WorldDurableMediumBinding>,
        source: Box<dyn WorldCheckpointReadSource>,
        view: WorldCheckpointReadView,
        selected_digest: Option<[u8; 32]>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Denial> {
        let (image, selected_coverage) = WorldCheckpointImage::read_view(
            source.as_ref(),
            view,
            binding.binding(),
            request,
            None,
        )?;
        Ok(Self {
            image,
            _source: source,
            selected_digest,
            selected_coverage,
            binding,
        })
    }

    fn same_tips(
        &self,
        source: &dyn WorldCheckpointReadSource,
        view: &WorldCheckpointReadView,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, Denial> {
        for journal in [
            WorldDurableJournal::Branches,
            WorldDurableJournal::Custody,
            WorldDurableJournal::Occurrences,
        ] {
            let admitted = self.image.coverage.journal(journal);
            if view.head(journal) != admitted.position {
                return Ok(false);
            }
            if admitted.position > self.selected_coverage.journal(journal).position {
                let record = source
                    .read_journal_record(request, journal, admitted.position)
                    .map_err(Denial::Medium)?;
                if record.position() != admitted.position
                    || record.digest() != admitted.digest
                    || digest(record.bytes(), request)? != admitted.digest
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

fn selected_digest(
    view: &WorldCheckpointReadView,
    request: &ExecutionRequest<'_, '_>,
) -> Result<Option<[u8; 32]>, Denial> {
    let Some((bytes, region)) = &view.selected else {
        return Ok(None);
    };
    let bytes = bytes.get(region.clone()).ok_or(Denial::Medium(
        crate::durability::WorldDurableFrameDenial::Malformed.into(),
    ))?;
    digest(bytes, request).map(Some)
}

fn digest(bytes: &[u8], request: &ExecutionRequest<'_, '_>) -> Result<[u8; 32], Denial> {
    super::super::framing::charge(request, bytes.len()).map_err(Denial::Medium)?;
    let mut digest = Sha256Digest::default();
    digest.update(bytes);
    Ok(digest.finish())
}
