//! Genuine Complete capture, issued only by the original Section's weak binding.
use super::{RelationalSectionCheckpointDenial as Denial, SectionPublication};
use std::sync::Weak;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_relational::facade::durability::{
    CompleteRelationalCheckpointPreparation, CompleteRelationalNativeCheckpoint,
    RelationalCheckpointArtifactPolicy, RelationalCheckpointMemberPlacement,
};
use worth_store::physical_runtime::{
    AnchoredRecordMember, AnchoredRecordMemberLocator, AnchoredRecords,
};

/// A genuine Native Complete capture and its SAME Store framing/selection owner.
/// Ordinary prepared sections cannot construct or become this result.
pub struct PreparedCompleteRelationalSection {
    pub(super) complete: CompleteRelationalNativeCheckpoint,
    pub(super) publication: SectionPublication,
    pub(super) section: super::super::admission_section::HomeAdmissionSection,
}

/// Preparation access to the original Section; idle clones retain no service,
/// source, selection, or lifecycle owner. A successful call owns its capture.
#[derive(Clone)]
pub struct RelationalSectionCompleteCheckpointPreparation {
    pub(super) native: CompleteRelationalCheckpointPreparation,
    pub(super) source: Weak<crate::cold_source::StoreColdSource>,
    pub(super) selection: Weak<dyn super::super::RelationalCheckpointSelectionSource>,
}

impl std::fmt::Debug for RelationalSectionCompleteCheckpointPreparation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("RelationalSectionCompleteCheckpointPreparation")
    }
}

impl RelationalSectionCompleteCheckpointPreparation {
    /// Descriptive counts from the SAME weak source used by this operation.
    pub fn cold_storage_reads(&self) -> Option<crate::RelationalStoreColdReadCounters> {
        self.source.upgrade().map(|source| source.counters())
    }
    pub(super) fn capture_native(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        member_placement: RelationalCheckpointMemberPlacement<'_>,
    ) -> Result<
        (
            CompleteRelationalNativeCheckpoint,
            std::sync::Arc<crate::cold_source::StoreColdSource>,
            std::sync::Arc<dyn super::super::RelationalCheckpointSelectionSource>,
        ),
        Denial,
    > {
        execution.consult().map_err(Denial::Execution)?;
        // Keep both original Store owners through the Native operation and
        // framing. Neither an upgraded runtime nor its services are retained here.
        let source = self.source.upgrade().ok_or(Denial::OwnerUnavailable)?;
        let selection = self.selection.upgrade().ok_or(Denial::OwnerUnavailable)?;
        let members = source
            .member_locators_for_request(execution)
            .map_err(Denial::ReadProtection)?;
        let complete = self
            .native
            .prepare(
                execution,
                RelationalCheckpointArtifactPolicy::ExternalMembers {
                    current_members: &members,
                    source: Some(source.clone()),
                },
                member_placement,
            )
            .map_err(Denial::Capture)?;
        Ok((complete, source, selection))
    }
}

impl PreparedCompleteRelationalSection {
    pub const HOME_ADMISSION_PROTOCOL: worth_foundational::facade::BoundaryProtocolIdentity =
        super::super::admission_section::PROTOCOL;
    pub fn validate_publication(&self) -> Result<(), Denial> {
        self.publication
            .validate_publication(self.complete.checkpoint())
    }
    /// The Home admission section in protocol order: its fixed header, the
    /// Native Complete source, the sealed image and the World companion. The
    /// Home frame copies these once; no contiguous section is ever built.
    pub fn admission_section(&self) -> [&[u8]; 4] {
        self.section.parts(self.complete.source_artifact())
    }
    /// Bytes of the Home admission section.
    pub fn admission_section_len(&self) -> usize {
        self.admission_section().iter().map(|part| part.len()).sum()
    }
    pub fn covered(&self) -> worth_relational::facade::publication::PatchStreamPosition {
        self.complete
            .checkpoint()
            .covered_position()
            .expect("encoded section has canonical coverage")
    }
    pub fn covered_transitions(
        &self,
    ) -> worth_relational::facade::branch::RelationalBranchTransitionSequence {
        self.complete
            .checkpoint()
            .covered_branch_transitions()
            .expect("encoded section has transition coverage")
    }
    pub fn validate_previous(&self, previous: &[u8]) -> Result<(), Denial> {
        self.publication.validate_previous(previous)
    }
    pub fn prepare_members(
        &self,
        previous: &[AnchoredRecordMemberLocator],
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            Vec<AnchoredRecordMember>,
            Option<ExecutionMemoryReservation>,
        ),
        Denial,
    > {
        self.publication.prepare_members(
            self.complete.checkpoint(),
            previous,
            &super::members::StagedChunks::new(),
            execution,
        )
    }
    /// `prepare_members`, adopting the chunks `staging` made durable instead
    /// of writing them; unchanged chunks are still carried from `previous`.
    pub fn prepare_staged_members(
        &self,
        previous: &[AnchoredRecordMemberLocator],
        staging: &super::RelationalCheckpointStaging,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            Vec<AnchoredRecordMember>,
            Option<ExecutionMemoryReservation>,
        ),
        Denial,
    > {
        self.publication.prepare_members(
            self.complete.checkpoint(),
            previous,
            staging.chunks(),
            execution,
        )
    }

    /// Assembles transport after staging new permanent members of at least
    /// `minimum_bytes`. Previously selected members keep their records.
    /// The capture retains its original byte custody through acknowledgement.
    pub fn stage_publication_members(
        &self,
        previous: &[AnchoredRecordMemberLocator],
        staging: (
            &mut super::RelationalCheckpointStaging,
            &AnchoredRecords<'_>,
        ),
        minimum_bytes: u64,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<super::members::Transport, Denial> {
        super::members::prepare_staging(
            self.complete.checkpoint(),
            &self.publication.custody.retained,
            previous,
            staging,
            minimum_bytes,
            execution,
        )
    }
    pub fn publication_subject(
        &self,
    ) -> Option<&worth_relational::facade::durability::OpaqueCapturedCheckpointSubject> {
        self.complete.checkpoint().publication_subject()
    }
    pub fn selection_protection(&self) -> super::RelationalCheckpointSelectionProtection {
        self.publication.selection_protection()
    }
    pub fn acknowledge_selected(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        context: &mut worth_execution::MapKernelContext<'_, '_>,
    ) -> Result<(), Denial> {
        self.publication
            .acknowledge_selected(self.complete.checkpoint(), execution, context)
    }
}
