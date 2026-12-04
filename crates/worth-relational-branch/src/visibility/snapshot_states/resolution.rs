use crate::history::retention::VisibilitySnapshotBasis;
use crate::runtime::state::subsystems::visibility::VisibilitySubsystem;
use crate::snapshots::data::{SnapshotHandle, SnapshotInspectionSummary};
use crate::visibility::cache_state::{materialize_exact_state, VisibilityCacheInputs};

use super::SnapshotState;

pub struct ResolvedVisibilitySnapshot {
    pub handle: SnapshotHandle,
    pub state: SnapshotState,
}

#[derive(Clone, Copy)]
pub struct SnapshotReadDirectory<'a> {
    visibility: &'a VisibilitySubsystem,
    runtime_identity: u64,
}

impl<'a> SnapshotReadDirectory<'a> {
    pub fn new(visibility: &'a VisibilitySubsystem, runtime_identity: u64) -> Self {
        Self {
            visibility,
            runtime_identity,
        }
    }
    pub fn is_active(self, id: crate::snapshots::data::SnapshotId) -> bool {
        self.visibility.active_handle_binding(id).is_some()
    }

    /// Inspect the same exact registered root used by a projection, without
    /// creating operation residency for a check that reads no regions.
    pub fn snapshot_is_readable(self, handle: &SnapshotHandle) -> bool {
        self.readable_selection(handle).is_some()
    }

    pub(crate) fn readable_selection(
        self,
        handle: &SnapshotHandle,
    ) -> Option<VisibilitySnapshotBasis> {
        self.selected_basis(handle)
            .filter(|basis| !basis.projection_root().has_materialization_unavailable())
    }

    fn selected_basis(self, handle: &SnapshotHandle) -> Option<VisibilitySnapshotBasis> {
        if handle.runtime_instance_id != self.runtime_identity {
            return None;
        }
        self.visibility
            .active_selected_basis(handle.snapshot_id)
            .or_else(|| self.visibility.published_selected_basis(handle.snapshot_id))
    }
}

pub fn resolve_snapshot_handle<'a>(
    directory: impl Into<SnapshotReadDirectory<'a>>,
    handle: &SnapshotHandle,
) -> Option<SnapshotHandle> {
    let directory = directory.into();
    if handle.runtime_instance_id != directory.runtime_identity {
        return None;
    }
    directory
        .visibility
        .active_handle(directory.runtime_identity, handle.snapshot_id)
        .or_else(|| {
            directory
                .visibility
                .published_snapshot_handle(directory.runtime_identity, handle.snapshot_id)
        })
}

/// Resolve the handle and its immutable data basis in the same owner lookup.
pub fn resolve_snapshot_binding<'a>(
    directory: impl Into<SnapshotReadDirectory<'a>>,
    handle: &SnapshotHandle,
) -> Option<(SnapshotHandle, VisibilitySnapshotBasis)> {
    let directory = directory.into();
    if handle.runtime_instance_id != directory.runtime_identity {
        return None;
    }
    directory
        .visibility
        .active_reading_binding(directory.runtime_identity, handle.snapshot_id)
        .or_else(|| {
            directory
                .visibility
                .published_reading_binding(directory.runtime_identity, handle.snapshot_id)
        })
        .map(|(snapshot, basis, _policy)| (snapshot, basis))
}

pub fn resolve_snapshot_basis<'a>(
    directory: impl Into<SnapshotReadDirectory<'a>>,
    handle: &SnapshotHandle,
) -> Option<VisibilitySnapshotBasis> {
    directory
        .into()
        .selected_basis(handle)
        .map(VisibilitySnapshotBasis::into_reading)
}

#[derive(Clone, Copy)]
pub struct SnapshotResolutionInputs<'a> {
    pub directory: SnapshotReadDirectory<'a>,
    pub cache: VisibilityCacheInputs<'a>,
}

/// Resolve a handle's state. `demand` admits the selected basis' regions
/// into its read residency before pins are assembled from them; a cached
/// state is rebased onto that demanded basis so the read borrows it.
pub fn resolve_snapshot_state<'a, E>(
    inputs: impl Into<SnapshotResolutionInputs<'a>>,
    handle: &SnapshotHandle,
    demand: impl FnOnce(&VisibilitySnapshotBasis) -> Result<(), E>,
) -> Result<Option<ResolvedVisibilitySnapshot>, E> {
    let inputs = inputs.into();
    if handle.runtime_instance_id != inputs.directory.runtime_identity {
        return Ok(None);
    }
    if let Some((resolved_handle, basis, _)) = inputs
        .directory
        .visibility
        .active_reading_binding(inputs.directory.runtime_identity, handle.snapshot_id)
    {
        demand(&basis)?;
        let state = materialize_selected_state(
            inputs.cache,
            &basis,
            !inputs.cache.policy.protect_active_snapshots,
        );
        return Ok(state.map(|state| ResolvedVisibilitySnapshot {
            handle: resolved_handle,
            state: state.within(basis),
        }));
    }

    resolve_published_snapshot_state(inputs, handle, demand)
}

fn resolve_published_snapshot_state<E>(
    inputs: SnapshotResolutionInputs<'_>,
    handle: &SnapshotHandle,
    demand: impl FnOnce(&VisibilitySnapshotBasis) -> Result<(), E>,
) -> Result<Option<ResolvedVisibilitySnapshot>, E> {
    let Some((resolved_handle, basis, read_policy)) = inputs
        .directory
        .visibility
        .published_reading_binding(inputs.directory.runtime_identity, handle.snapshot_id)
    else {
        return Ok(None);
    };
    demand(&basis)?;
    let state = materialize_selected_state(inputs.cache, &basis, true).unwrap_or_else(|| {
        basis.clone().build_visibility_state(
            inputs.directory.runtime_identity,
            handle.snapshot_id,
            read_policy,
        )
    });
    Ok(Some(ResolvedVisibilitySnapshot {
        handle: resolved_handle,
        state: state.within(basis),
    }))
}

pub fn resolve_snapshot_inspection<'a>(
    directory: impl Into<SnapshotReadDirectory<'a>>,
    handle: &SnapshotHandle,
) -> Option<SnapshotInspectionSummary> {
    let directory = directory.into();
    let handle = resolve_snapshot_handle(directory, handle)?;
    let basis = resolve_snapshot_basis(directory, &handle)?;
    let counts = basis.projection_root().live_counts();
    Some(SnapshotInspectionSummary {
        branch_id: handle.branch_id().clone(),
        version_id: handle.version_id,
        root_id: Some(basis.projection_root().id()),
        entity_count: counts.entities,
        relation_count: counts.relations,
        pinned_entity_count: 0,
        pinned_relation_count: 0,
    })
}

fn materialize_selected_state(
    inputs: VisibilityCacheInputs<'_>,
    basis: &VisibilitySnapshotBasis,
    allow_recent_admission: bool,
) -> Option<SnapshotState> {
    let key = basis.key();
    materialize_exact_state(inputs, key, allow_recent_admission, || {
        basis.clone().build_visibility_state(
            inputs.runtime_identity,
            crate::snapshots::data::SnapshotId(0),
            crate::snapshots::data::SnapshotReadPolicy::ImmutablePinnedNoLazyMutation,
        )
    })
}
