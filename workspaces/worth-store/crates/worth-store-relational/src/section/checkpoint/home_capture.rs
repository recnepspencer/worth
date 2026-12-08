//! An unframed genuine Home capture becomes one final admission section.
use super::complete::{
    PreparedCompleteRelationalSection, RelationalSectionCompleteCheckpointPreparation,
};
use super::publication::SectionPublication;
use super::selection_custody::SectionSelectionCustody;
use super::{RelationalSectionCheckpointDenial as Denial, RelationalStoreSection};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIdentity;
use worth_relational::facade::durability::{
    CompleteRelationalNativeCheckpoint, RelationalCheckpointAdmissionArtifact,
    RelationalCheckpointMemberPlacement,
};
use worth_store::physical_runtime::AnchoredRecords;

/// Original Native capture, its sealed image, and the SAME live selection fence.
/// This phase has no serialized predecessor and cannot be selected or ACKed.
pub struct CapturedHomeRelationalSection {
    complete: CompleteRelationalNativeCheckpoint,
    custody: SectionSelectionCustody,
    image: RelationalCheckpointAdmissionArtifact,
}

impl RelationalSectionCompleteCheckpointPreparation {
    /// Captures the Home's Complete section, staging each newly encoded
    /// member through `staging`. Finalization adopts these records alongside
    /// the selected section. A refused attempt is released by its session owner.
    pub fn prepare_home(
        &self,
        home: HomeIdentity,
        world_through: [u64; 3],
        world_digest: [u8; 32],
        staging: &mut super::RelationalCheckpointStaging,
        records: &AnchoredRecords<'_>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<CapturedHomeRelationalSection, Denial> {
        let mut sink = staging.capture_sink(records);
        let captured = self.capture_native(
            request,
            RelationalCheckpointMemberPlacement::Streamed(&mut sink),
        );
        let (complete, source, selection) = captured.map_err(|denial| sink.attribute(denial))?;
        let mut custody =
            SectionSelectionCustody::prepare(&source, complete.checkpoint(), request)?;
        custody.selection = Some(selection);
        CapturedHomeRelationalSection::from_capture(
            complete,
            custody,
            home,
            world_through,
            world_digest,
            request,
        )
    }
}

impl RelationalStoreSection {
    #[cfg(feature = "certification-test-authority")]
    pub(crate) fn capture_complete_home_checkpoint(
        &self,
        complete: Option<CompleteRelationalNativeCheckpoint>,
        home: HomeIdentity,
        world_through: [u64; 3],
        world_digest: [u8; 32],
        request: &ExecutionRequest<'_, '_>,
        observe_capture: Option<
            &dyn Fn(&worth_relational::facade::durability::RelationalNativeCheckpoint),
        >,
    ) -> Result<CapturedHomeRelationalSection, Denial> {
        let complete = match complete {
            Some(complete) => complete,
            None => {
                self.complete_checkpoint_preparation()
                    .capture_native(request, RelationalCheckpointMemberPlacement::Retained)?
                    .0
            }
        };
        if let Some(observe) = observe_capture {
            observe(complete.checkpoint());
        }
        let mut custody =
            SectionSelectionCustody::prepare(&self.cold_source, complete.checkpoint(), request)?;
        custody.selection = Some(self.checkpoint_selection.clone());
        CapturedHomeRelationalSection::from_capture(
            complete,
            custody,
            home,
            world_through,
            world_digest,
            request,
        )
    }
}

impl CapturedHomeRelationalSection {
    fn from_capture(
        complete: CompleteRelationalNativeCheckpoint,
        custody: SectionSelectionCustody,
        home: HomeIdentity,
        world_through: [u64; 3],
        world_digest: [u8; 32],
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Denial> {
        let image = complete
            .admission_image()
            .seal_home(home, world_through, world_digest, request)
            .map_err(Denial::AdmissionImage)?;
        Ok(Self {
            complete,
            custody,
            image,
        })
    }
    pub fn admission_image(&self) -> &RelationalCheckpointAdmissionArtifact {
        &self.image
    }
    /// Consume the actual original capture; the caller supplies its SAME World companion.
    pub fn bind_home_admission_section(
        self,
        world_companion: &[u8],
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<PreparedCompleteRelationalSection, Denial> {
        let section = super::super::admission_section::encode(
            self.complete.source_artifact(),
            self.image,
            world_companion,
            request,
        )?;
        // Selection compares only the fixed header's coordinates; the
        // children stay with their owners until the Home frame copies them.
        let header_memory = request
            .reserve_retained_memory(section.header().len() as u64)
            .map_err(Denial::Execution)?;
        let publication = SectionPublication::from_custody(
            self.custody,
            Some(self.complete.initial_predecessor()),
            section.header().to_vec(),
            header_memory,
        );
        Ok(PreparedCompleteRelationalSection {
            complete: self.complete,
            publication,
            section,
        })
    }
}
