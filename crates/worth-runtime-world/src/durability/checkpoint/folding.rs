//! Fold the admitted selected image and only its original uncovered W tails.
use super::{
    WorldCheckpointCoverage, WorldCheckpointImage, WorldCheckpointReadSource,
    WorldCheckpointReadView,
};
use crate::durability::{WorldDurableHomeBinding, WorldReadmissionDenial as Denial};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::WorldDurableJournal;

impl WorldCheckpointImage {
    pub(crate) fn read_protected_source(
        source: &dyn WorldCheckpointReadSource,
        binding: &WorldDurableHomeBinding,
        request: &ExecutionRequest<'_, '_>,
        selected_native: Option<
            &mut Option<
                std::sync::Arc<worth_relational::facade::durability::RelationalWorldSourceCatalog>,
            >,
        >,
    ) -> Result<(Self, WorldCheckpointCoverage), Denial> {
        let view = source.read(request).map_err(Denial::Medium)?;
        Self::read_view(source, view, binding, request, selected_native)
    }

    pub(super) fn read_view(
        source: &dyn WorldCheckpointReadSource,
        mut view: WorldCheckpointReadView,
        binding: &WorldDurableHomeBinding,
        request: &ExecutionRequest<'_, '_>,
        selected_native: Option<
            &mut Option<
                std::sync::Arc<worth_relational::facade::durability::RelationalWorldSourceCatalog>,
            >,
        >,
    ) -> Result<(Self, WorldCheckpointCoverage), Denial> {
        let has_selected = view.selected.is_some();
        let mut image = match view.selected.take() {
            Some((bytes, region)) => {
                let bytes = bytes.get(region).ok_or(Denial::Medium(
                    crate::durability::WorldDurableFrameDenial::Malformed.into(),
                ))?;
                Self::decode_selected(bytes, binding, request)?
            }
            None => Self::empty(binding),
        };
        let selected_coverage = image.coverage.clone();
        let selected_retirements = image.retired_history.len();
        if let Some(output) = selected_native {
            *output = if has_selected {
                Some(
                    crate::durability::prepared_home_source::native_catalog::prepare(
                        &image, request, None,
                    )?,
                )
            } else {
                None
            };
        }
        for journal in [
            WorldDurableJournal::Branches,
            WorldDurableJournal::Custody,
            WorldDurableJournal::Occurrences,
        ] {
            let covered = image.coverage.journal(journal).position;
            let head = view.head(journal);
            if covered > head {
                return Err(Denial::JournalSourceMismatch);
            }
            let mut position = covered;
            while position < head {
                position = position
                    .checked_add(1)
                    .ok_or(Denial::JournalSourceMismatch)?;
                let record = source
                    .read_journal_record(request, journal, position)
                    .map_err(Denial::Medium)?;
                if record.position != position {
                    return Err(Denial::JournalSourceMismatch);
                }
                image.admit_journal_record(
                    journal,
                    position,
                    record.digest,
                    record.bytes.as_ref(),
                    request,
                )?;
            }
        }
        image.resolve_collected_history(request)?;
        if selected_retirements != image.retired_history.len() {
            // The later retirement changed the horizon covered by these rows.
            image.selected_mainline = Default::default();
        }
        image.resolve_root_adoptions(image.binding.incarnation(), request)?;
        image.resolve_reference_policies(image.binding.incarnation())?;
        image.validate_open_identities(request)?;
        Ok((image, selected_coverage))
    }
}
