//! Exact projection is immutable native custody, with no owner borrow.
use super::VisibilityProjectionView;
use crate::identity::data::VersionId;
use crate::runtime::state::subsystems::services::instrumentation::RuntimeInstrumentation;
use crate::visibility::snapshot_states::{ResidentVisibilitySnapshotBasis, SnapshotStateBasis};
pub struct PinnedProjectionSource<'a> {
    pub coupled_availability:
        Option<&'a std::sync::Arc<super::coupled_availability::CoupledReadAvailability>>,
    pub resident: &'a ResidentVisibilitySnapshotBasis,
    pub runtime_identity: u64,
    pub current_version: VersionId,
    pub instrumentation: &'a RuntimeInstrumentation,
}

impl VisibilityProjectionView {
    pub(crate) fn from_resident_basis(
        resident: &ResidentVisibilitySnapshotBasis,
        runtime_identity: u64,
        current_version: VersionId,
        instrumentation: &RuntimeInstrumentation,
    ) -> Self {
        Self {
            coupled_availability: None,
            runtime_identity,
            current_version,
            instrumentation: instrumentation.clone(),
            symbols: resident.symbols().clone(),
            empty_history_schema: None,
            resident: Some(resident.clone()),
            basis: SnapshotStateBasis::Exact(resident.basis().clone()),
        }
    }

    pub(crate) fn from_pinned<'a>(read: impl Into<PinnedProjectionSource<'a>>) -> Self {
        let source = read.into();
        let mut view = Self::from_resident_basis(
            source.resident,
            source.runtime_identity,
            source.current_version,
            source.instrumentation,
        );
        view.coupled_availability = source.coupled_availability.cloned();
        view
    }
}

impl VisibilityProjectionView {
    pub(crate) fn retain_pinning_metadata(
        &self,
    ) -> (
        crate::identity::data::VersionId,
        crate::runtime::state::subsystems::services::instrumentation::RuntimeInstrumentation,
        crate::symbols::data::StringInterner,
    ) {
        (
            self.current_version,
            self.instrumentation.clone(),
            self.symbols.interner_snapshot(),
        )
    }
}
