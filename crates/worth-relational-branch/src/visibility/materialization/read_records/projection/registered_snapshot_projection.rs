//! Select one registered exact root before creating its read projection.
use super::creation::ProjectionInputs;
use super::VisibilityProjectionView;
use crate::visibility::snapshot_states::SnapshotStateBasis;

impl VisibilityProjectionView {
    pub(crate) fn from_snapshot(
        projection: ProjectionInputs<'_>,
        directory: crate::visibility::snapshot_states::resolution::SnapshotReadDirectory<'_>,
        handle: &crate::snapshots::data::SnapshotHandle,
    ) -> Option<Self> {
        let basis = directory.readable_selection(handle)?.into_reading();
        Some(Self::new(projection, SnapshotStateBasis::Exact(basis)))
    }
}
