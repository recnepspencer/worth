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

    /// An ordinary append may leave its successor root resident after its
    /// WAL barrier. New preparation fields must declare their eligibility.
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
            } => batch
                .anchor_advances
                .iter()
                .all(|advance| advance.released.is_empty()),
            PreparedPhysicalMutationData::Unplanned { copy: Some(_), .. }
            | PreparedPhysicalMutationData::Planned { .. } => false,
        };
        fresh
            && append_content
            && preserves_capacity
            && retains_all_routes
            && !data_planned
            && !selected_segment_rewrite
            && *rewrite_pages == 0
            && rewrite_anchor.is_none()
            && sealed_repack.is_none()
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
