use super::{
    PreparedPhysicalMutation, PreparedPhysicalMutationData, PreparedPhysicalRootProjection,
};

impl PreparedPhysicalMutation {
    pub(in crate::physical_runtime::record_serving) fn planned_root(
        &self,
    ) -> Option<&PreparedPhysicalRootProjection> {
        match self.data.as_ref() {
            PreparedPhysicalMutationData::Planned { root, .. } => Some(root),
            PreparedPhysicalMutationData::Unplanned { .. } => None,
        }
    }

    /// An ordinary append, or exactly the shape `mark_sealed_page_repack`
    /// produces, may leave its successor root resident after its WAL barrier.
    /// A covered repack's member is replayable like an append (recovery folds
    /// its relocations and page removals into the chain), its displaced file
    /// settles when a checkpoint publishes its root, and that file is retired
    /// only under a checkpoint captured past it. New preparation fields must
    /// declare their eligibility.
    pub(in crate::physical_runtime::record_serving) fn commits_wal_first(&self) -> bool {
        use super::super::PhysicalManifestCapacityTransition as Capacity;
        use super::{
            PhysicalMutationAdmissionDisposition as Admission,
            SelectedRecordContentClass as Content,
        };
        let Self {
            admission: _,
            data,
            data_planned,
            placement: _,
            manifest_capacity_transition,
            deadline: _,
            group_queue_admission: _,
            signal_profile: _,
            durability_policy_basis: _,
            resources: _,
            start: _,
            selected_segment_rewrite,
            rewrite_pages,
            source_root_generation: _,
            rewrite_anchor,
            sealed_repack,
            blob_record_kind,
            selected_content_class,
            inline_only: _,
            derived_directory_basis,
            released_drop_basis,
            released_directory_record,
            released_control_placement,
            reuse_declaration_basis,
        } = self;
        let fresh = match self.disposition() {
            Admission::Fresh => true,
            Admission::DuplicateUnresolved => false,
        };
        let append_content = match selected_content_class {
            Content::Opaque | Content::BTreeNode { .. } => true,
            Content::UnknownLegacy | Content::Blob(_) | Content::DerivedDirectory => false,
        };
        let preserves_capacity = match manifest_capacity_transition {
            Capacity::PreserveCurrent => true,
            Capacity::ReconstructToRequested => false,
        };
        let retains_all_routes = match data.as_ref() {
            PreparedPhysicalMutationData::Unplanned {
                batch,
                materialization: _,
                copy: None,
            } => batch.anchor_advances.iter().all(|advance| {
                advance.released.is_empty()
                    // The staging receipt leaves an authoritative ledger on
                    // media, so an unclean stop can reclaim every listed member.
                    && !crate::physical_runtime::anchored_records::is_staging_ledger(advance.name)
            }),
            PreparedPhysicalMutationData::Unplanned { copy: Some(_), .. }
            | PreparedPhysicalMutationData::Planned { .. } => false,
        };
        let ordinary_append = append_content
            && !selected_segment_rewrite
            && *rewrite_pages == 0
            && sealed_repack.is_none();
        let sealed_repack_shape = sealed_repack.is_some()
            && *selected_segment_rewrite
            && *rewrite_pages == 1
            && matches!(selected_content_class, Content::UnknownLegacy);
        fresh
            && preserves_capacity
            && retains_all_routes
            && !data_planned
            && rewrite_anchor.is_none()
            && (ordinary_append || sealed_repack_shape)
            && blob_record_kind.is_none()
            && derived_directory_basis.is_none()
            && released_drop_basis.is_none()
            && !released_directory_record
            && released_control_placement.is_none()
            && reuse_declaration_basis.is_none()
    }

    pub(in crate::physical_runtime) fn planned_frame_count_and_bytes(&self) -> Option<(u64, u64)> {
        match self.data.as_ref() {
            PreparedPhysicalMutationData::Planned { data, .. } => {
                Some(data.frame_count_and_bytes())
            }
            PreparedPhysicalMutationData::Unplanned { .. } => None,
        }
    }
}
