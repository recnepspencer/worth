use std::sync::Arc;
use worth_execution::ExecutionImmutableBytes;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator;

pub mod component_custody;
pub mod component_roster;
pub use component_roster::RelationalCheckpointComponentRoster;
pub mod publication_binding;
pub mod region_publications;
use region_publications::CapturedRegionPublications;
pub mod roster_corruption;
#[cfg(test)]
pub mod tests;
use component_custody::ComponentCaptureCustody;
pub(in crate::internal_port::durability) use component_custody::OriginalCheckpointRead;

/// Opaque native bytes for one complete Relational recovery checkpoint.
///
/// Construction accepts untrusted bytes deliberately: admission belongs to
/// the recovery authority, where codec integrity and runtime continuity are
/// checked together. Callers can retain or transport the bytes, but cannot
/// inspect or selectively rewrite Relational truth through this type.
/// Clones share immutable byte backing and retain the same selected region;
/// they do not clone or confer recovery authority.
pub struct RelationalNativeCheckpoint {
    component_custody: ComponentCaptureCustody,
    bytes: ExecutionImmutableBytes,
    region: std::ops::Range<usize>,
    captured_sections: Option<NativeCheckpointSectionBytes>,
    captured_coverage: Option<NativeCheckpointCoverage>,
    members: super::CapturedCheckpointMembers,
    isolated_members: Arc<[RelationalDurableMemberLocator]>,
    publications: CapturedRegionPublications,
    manifest_publication: Option<crate::runtime::state::subsystems::durability::checkpoint_selection::RelationalCheckpointManifestPublication>,
    canonical_publication:
        Option<crate::durability::checkpoint_history::publication::CanonicalCheckpointPublication>,
    publication: Option<Arc<crate::durability::published_medium::CheckpointPublication>>,
}

/// What a captured checkpoint covers: its last commit position and its last
/// branch transition sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NativeCheckpointCoverage {
    position: contracts::publication::patch::data::patch_position::PatchStreamPosition,
    transitions: contracts::branch::transition::sequence::RelationalBranchTransitionSequence,
}

/// Actual MessagePack value bytes emitted during one native capture. The
/// remainder contains map keys, framing, and small checkpoint metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeCheckpointSectionBytes {
    pub total: usize,
    pub envelopes: usize,
    pub branch_roots: usize,
    pub branch_cells: usize,
    pub partition_mirror: usize,
    pub derived_indexes: usize,
    pub framing_and_metadata: usize,
}

impl Clone for RelationalNativeCheckpoint {
    fn clone(&self) -> Self {
        Self {
            component_custody: self.component_custody.clone(),
            bytes: self.bytes.clone(),
            region: self.region.clone(),
            captured_sections: self.captured_sections,
            captured_coverage: self.captured_coverage,
            members: self.members.clone(),
            isolated_members: self.isolated_members.clone(),
            publications: self.publications.clone(),
            manifest_publication: self.manifest_publication.clone(),
            canonical_publication: self.canonical_publication.clone(),
            publication: self.publication.clone(),
        }
    }
}

impl std::fmt::Debug for RelationalNativeCheckpoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RelationalNativeCheckpoint")
            .field("byte_len", &self.bytes().len())
            .finish_non_exhaustive()
    }
}

impl PartialEq for RelationalNativeCheckpoint {
    fn eq(&self, other: &Self) -> bool {
        self.bytes() == other.bytes()
    }
}

impl Eq for RelationalNativeCheckpoint {}

impl RelationalNativeCheckpoint {
    pub fn from_untrusted_bytes(bytes: impl Into<Box<[u8]>>) -> Self {
        let bytes = bytes.into();
        let region = 0..bytes.len();
        Self {
            component_custody: ComponentCaptureCustody::default(),
            bytes: ExecutionImmutableBytes::from_external_bytes(Arc::new(bytes)),
            region,
            captured_sections: None,
            captured_coverage: None,
            members: Default::default(),
            isolated_members: Arc::new([]),
            publications: Default::default(),
            manifest_publication: None,
            canonical_publication: None,
            publication: None,
        }
    }

    /// Retain an embedded native payload without copying its enclosing buffer.
    /// The caller shares immutable backing; the selected range stays private.
    /// Recovery still authenticates and readmits the selected native bytes.
    pub fn from_untrusted_bytes_region(
        bytes: ExecutionImmutableBytes,
        region: std::ops::Range<usize>,
    ) -> Result<Self, &'static str> {
        if bytes.get(region.clone()).is_none() {
            return Err("native checkpoint byte region is out of bounds");
        }
        Ok(Self {
            component_custody: ComponentCaptureCustody::default(),
            bytes,
            region,
            captured_sections: None,
            captured_coverage: None,
            members: Default::default(),
            isolated_members: Arc::new([]),
            publications: Default::default(),
            manifest_publication: None,
            canonical_publication: None,
            publication: None,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[self.region.clone()]
    }

    /// Members to publish atomically with the manifest. Inline artifacts also
    /// expose their selected members; their bytes already contain the same set.
    pub fn members(&self) -> &[worth_relational_storage::internal_port::storage::data::checkpoint_member::RelationalCheckpointMember]{
        self.members.entries()
    }

    /// The managed-index chunk members, in locator order. They can be
    /// rebuilt from canonical rows: place each in a separate extent so
    /// damaged posting bytes cannot damage canonical records.
    pub fn isolated_members(&self) -> &[RelationalDurableMemberLocator] {
        &self.isolated_members
    }

    pub(crate) fn with_isolated_members(
        mut self,
        members: impl Iterator<Item = RelationalDurableMemberLocator>,
    ) -> Self {
        let mut members = members.collect::<Vec<_>>();
        members.sort_unstable();
        members.dedup();
        self.isolated_members = members.into();
        self
    }

    pub(crate) fn with_component_holds(
        mut self,
        holds: Vec<
            worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasis,
        >,
    ) -> Self {
        self.component_custody = ComponentCaptureCustody::new(holds);
        self
    }

    pub(in crate::internal_port::durability) fn with_complete_component_holds(
        mut self,
        holds: crate::durability::authority::checkpoint_components::CompleteComponentHolds,
        region_cells: worth_execution::ExecutionArray<
            Arc<worth_relational_storage::internal_port::storage::residency::cell::RelationalRegionResidency>,
        >,
        original: Option<OriginalCheckpointRead>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, contracts::durability::data::native_checkpoint_capture_denial::RelationalNativeCheckpointCaptureDenial>{
        self.component_custody =
            ComponentCaptureCustody::prepare_for_request(holds, region_cells, original, execution)
                .map_err(contracts::durability::data::native_checkpoint_capture_denial::RelationalNativeCheckpointCaptureDenial::Request)?;
        Ok(self)
    }

    pub(crate) fn retains_reconstructed_regions(&self) -> Result<bool, ()> {
        self.component_custody.retains_reconstructed_regions()
    }

    pub(crate) fn release_component_holds(&self) {
        self.component_custody.release();
    }

    pub(crate) fn with_captured_members(
        mut self,
        members: super::CapturedCheckpointMembers,
    ) -> Self {
        self.members = members;
        self
    }

    /// Ask the attached medium about this original capture, then acknowledge
    /// its actual selection. Progress remains owned across caller interruption.
    pub fn acknowledge_selected(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        context: &mut worth_execution::MapKernelContext<'_, '_>,
    ) -> Result<(), worth_relational_storage::internal_port::durability::medium::checkpoint_acknowledgement_denial::RelationalCheckpointAcknowledgementDenial>{
        self.publication.as_ref().ok_or(worth_relational_storage::internal_port::durability::medium::checkpoint_acknowledgement_denial::RelationalCheckpointAcknowledgementDenial::CaptureNotBound)?
            .advance(execution,context)
    }

    /// Observe this capture's historical progress without advancing it.
    /// Unbound decoded bytes have no progress; an active driver returns Busy.
    pub fn acknowledgement_progress(
        &self,
    ) -> Result<
        Option<crate::durability::published_medium::RelationalCheckpointAcknowledgementProgress>,
        worth_relational_storage::internal_port::durability::medium::checkpoint_acknowledgement_denial::RelationalCheckpointAcknowledgementDenial,
    >{
        self.publication
            .as_ref()
            .map(|owner| owner.progress())
            .transpose()
    }

    pub fn publication_subject(
        &self,
    ) -> Option<&crate::durability::published_medium::OpaqueCapturedCheckpointSubject> {
        self.publication
            .as_ref()
            .map(|publication| publication.subject())
    }

    /// Admission of an adapter's actual read source precedes physical effects.
    /// This does not certify selection or mint acknowledgement authority.
    pub fn validate_publication_source(
        &self,
        source: &Arc<dyn worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource>,
    ) -> Result<(), worth_relational_storage::internal_port::durability::medium::checkpoint_acknowledgement_denial::RelationalCheckpointAcknowledgementDenial>{
        use worth_relational_storage::internal_port::durability::medium::checkpoint_acknowledgement_denial::RelationalCheckpointAcknowledgementDenial as Denial;
        if self.publication.is_none() {
            return Err(Denial::CaptureNotBound);
        }
        if !self
            .manifest_publication
            .as_ref()
            .is_some_and(|publication| publication.source_matches(source))
        {
            return Err(Denial::ForeignSource);
        }
        self.manifest_publication
            .as_ref()
            .expect("validated bound capture")
            .validate_coverage()?;
        Ok(())
    }

    pub(crate) fn canonical_publication(
        &self,
    ) -> Option<&crate::durability::checkpoint_history::publication::CanonicalCheckpointPublication>
    {
        self.canonical_publication.as_ref()
    }
    pub(crate) fn with_canonical_publication(
        mut self,
        publication: Option<
            crate::durability::checkpoint_history::publication::CanonicalCheckpointPublication,
        >,
    ) -> Self {
        self.canonical_publication = publication;
        self
    }

    pub(crate) fn manifest_publication(
        &self,
    ) -> Option<&crate::runtime::state::subsystems::durability::checkpoint_selection::RelationalCheckpointManifestPublication>{
        self.manifest_publication.as_ref()
    }
    /// Count of captured region publications this capture's acknowledgement
    /// places; a counted read-only observation of its DATA work.
    pub fn region_publication_count(&self) -> usize {
        self.publications.entries().len()
    }

    pub(crate) fn region_publications(
        &self,
    ) -> &[worth_relational_storage::internal_port::storage::residency::checkpoint_capture::RelationalCheckpointRegionPublication]{
        self.publications.entries()
    }

    pub(crate) fn with_region_publications(
        mut self,
        publications: Vec<worth_relational_storage::internal_port::storage::residency::checkpoint_capture::RelationalCheckpointRegionPublication>,
    ) -> Self {
        self.publications = CapturedRegionPublications::from_ordinary(publications);
        self
    }

    pub(in crate::internal_port::durability) fn with_complete_region_publications(
        mut self,
        count: usize,
        publications: impl IntoIterator<
            Item = worth_relational_storage::internal_port::storage::residency::checkpoint_capture::RelationalCheckpointRegionPublication,
        >,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, contracts::durability::data::native_checkpoint_capture_denial::RelationalNativeCheckpointCaptureDenial>{
        self.publications =
            CapturedRegionPublications::capture_for_request(count, publications, execution)?;
        Ok(self)
    }

    pub(crate) fn with_manifest_publication(
        mut self,
        publication: Option<crate::runtime::state::subsystems::durability::checkpoint_selection::RelationalCheckpointManifestPublication>,
    ) -> Self {
        self.manifest_publication = publication;
        self
    }

    /// Available only on a checkpoint captured by this runtime, not bytes
    /// received from a caller or an enclosing checkpoint container.
    pub fn captured_sections(&self) -> Option<NativeCheckpointSectionBytes> {
        self.captured_sections
    }

    pub(crate) fn from_captured_bytes(
        bytes: ExecutionImmutableBytes,
        sections: NativeCheckpointSectionBytes,
        position: contracts::publication::patch::data::patch_position::PatchStreamPosition,
        transitions: contracts::branch::transition::sequence::RelationalBranchTransitionSequence,
    ) -> Self {
        let region = 0..bytes.len();
        Self {
            component_custody: ComponentCaptureCustody::default(),
            bytes,
            region,
            members: Default::default(),
            isolated_members: Arc::new([]),
            publications: Default::default(),
            manifest_publication: None,
            canonical_publication: None,
            publication: None,
            captured_sections: Some(sections),
            captured_coverage: Some(NativeCheckpointCoverage {
                position,
                transitions,
            }),
        }
    }

    /// The last canonical position this checkpoint includes, known only for a
    /// checkpoint this process captured. A medium files the checkpoint under
    /// this position; recovery checks the decoded checkpoint against it.
    pub fn covered_position(
        &self,
    ) -> Option<contracts::publication::patch::data::patch_position::PatchStreamPosition> {
        self.captured_coverage.map(|coverage| coverage.position)
    }

    /// The last branch transition sequence this checkpoint includes, known
    /// only for a checkpoint this process captured. A medium files it beside
    /// the covered position; recovery checks the decoded checkpoint against it.
    pub fn covered_branch_transitions(
        &self,
    ) -> Option<contracts::branch::transition::sequence::RelationalBranchTransitionSequence> {
        self.captured_coverage.map(|coverage| coverage.transitions)
    }
}
