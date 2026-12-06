//! Persistence adapter for the dedicated global Native receiver.
use crate::{
    cold_source::{RelationalStorePlacement, StoreColdSource},
    journal_medium::StoreJournalMedium,
    section::{checkpoint, prepare_ordinary_source},
    PreparedRelationalSection, RelationalCheckpointSelectionSource,
    RelationalSectionCheckpointDenial, RelationalSectionReadmissionDenial,
};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_relational::facade::durability::{
    RelationalCheckpointArtifactPolicy, RelationalDurableColdSource, RelationalDurableMedium,
    RelationalDurableReadProtection, RelationalDurableRecoverySource, RelationalNativeCheckpoint,
    RelationalNativeCheckpointCaptureDenial,
};
use worth_store::physical_runtime::{
    AdmittedRecordPlacementPolicy, AnchoredRecord, ServingPhysicalRuntime,
};

pub struct GlobalRelationalSection {
    source: Arc<StoreColdSource>,
    selection: Arc<dyn RelationalCheckpointSelectionSource>,
}

pub struct OpenedGlobalRelationalSection {
    pub section: GlobalRelationalSection,
    pub medium: Box<dyn RelationalDurableMedium>,
    pub recovery: RelationalDurableRecoverySource,
}

impl GlobalRelationalSection {
    /// Resolve the selected global checkpoint and its uncovered canonical tail.
    pub fn open(
        serving: Arc<ServingPhysicalRuntime>,
        placement: AdmittedRecordPlacementPolicy,
        selection: Arc<dyn RelationalCheckpointSelectionSource>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<OpenedGlobalRelationalSection, RelationalSectionReadmissionDenial> {
        use RelationalSectionReadmissionDenial as Denial;
        let lane = RelationalStorePlacement::Global;
        let source = StoreColdSource::for_placement(serving.clone(), request, lane)
            .map_err(Denial::Execution)?;
        use crate::RelationalStoreMemberSelectionDenial as Selection;
        let selected = serving
            .anchored_records()
            .map_err(Selection::Unavailable)
            .and_then(|records| {
                records
                    .read(lane.checkpoint(), 1 << 30)
                    .map_err(Selection::Read)
            })
            .map_err(Denial::MemberSelection)?;
        let (membership, bytes) = selected.map(AnchoredRecord::into_parts).unzip();
        let checkpoint =
            prepare_ordinary_source(&source, bytes.as_deref().zip(membership.as_ref()), request)?;
        let observed: Arc<dyn RelationalDurableColdSource> = source.clone();
        let protection = RelationalDurableReadProtection::capture(&observed, request)
            .map_err(Denial::OwnedSource)?;
        let recovery = RelationalDurableRecoverySource::from_protected_source(
            request,
            checkpoint,
            observed,
            &protection,
        )
        .map_err(Denial::OwnedSource)?;
        let medium = Box::new(StoreJournalMedium::new(
            serving,
            placement,
            source.clone(),
            selection.clone(),
        ));
        Ok(OpenedGlobalRelationalSection {
            section: Self { source, selection },
            medium,
            recovery,
        })
    }

    pub fn prepare_checkpoint(
        &self,
        request: &ExecutionRequest<'_, '_>,
        capture: impl FnOnce(
            RelationalCheckpointArtifactPolicy<'_>,
        ) -> Result<
            RelationalNativeCheckpoint,
            RelationalNativeCheckpointCaptureDenial,
        >,
    ) -> Result<PreparedRelationalSection, RelationalSectionCheckpointDenial> {
        use RelationalSectionCheckpointDenial as Denial;
        let members = self
            .source
            .member_locators_for_request(request)
            .map_err(Denial::ReadProtection)?;
        let captured = capture(RelationalCheckpointArtifactPolicy::ExternalMembers {
            current_members: &members,
            source: Some(self.source.clone()),
        })
        .map_err(Denial::Capture)?;
        let mut prepared = checkpoint::prepare_captured(&self.source, captured, request)?;
        prepared.bind_selection(self.selection.clone());
        Ok(prepared)
    }
}
