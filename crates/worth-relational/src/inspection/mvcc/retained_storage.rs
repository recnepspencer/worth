//! Opt-in, load-free census of authoritative owner allocations, outside publication.
use super::sharing::{
    accounting::RelationalAuthoritativeAllocationAccounting,
    RelationalBranchSharingInspectionDenial,
};
use crate::branch::RelationalBranchRoot;
use crate::history::{data::CommitId, RelationalCommitArtifact};
use crate::runtime::RelationalRuntime;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub use work::RelationalRetainedStorageWork;
pub(crate) use worth_relational_branch::internal_port::inspection::mvcc::retained_storage::work;

/// Failure yields no partial or weakened byte total.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationalRetainedStorageInspectionDenial {
    PublicationBusy,
    OwnerInventory(RelationalBranchSharingInspectionDenial),
}

/// Native owner-defined authoritative allocation categories, not total heap.
///
/// Root classes are disjoint by current, then held, then reclaimable precedence.
/// Their byte totals are incremental allocation unions in that order. Catalog
/// storage is separate and remains append-only regardless of reader release.
/// Nested optional authority records use their existing canonical encoded
/// footprint convention, rather than an allocator layout measurement.
/// Persistent aspect backing nested in an entity or relation payload carrier
/// is visited per physical allocation and deduplicated across carriers, arenas,
/// and root classes by live allocation identity (schema contracts remain under
/// `RootSchemaAuthority`). An unrepresentable extent or total refuses the
/// census; none is saturated.
/// Optional caches/index estimates, allocator-private headers, diagnostics and
/// inspection backing are excluded, as are unpublished candidate roots and
/// transaction working sets. A cold/unlinked root refuses the census.
///
/// Publication is quiescent, but concurrent reader Drop and lazy residency are
/// not globally locked: classification describes the actual owner-row visit,
/// before diagnostic clones. It grants no reclamation or currentness authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationalRetainedStorageObservation {
    /// Work performed only by this explicit diagnostic walk.
    pub work: RelationalRetainedStorageWork,
    pub current_roots: usize,
    /// Noncurrent, nonreclaimable owner rows, including reservations or other custody.
    pub held_roots: usize,
    pub reclaimable_roots: usize,
    pub catalog_artifacts: usize,
    pub current_root_authoritative_bytes: u64,
    pub held_history_only_authoritative_bytes: u64,
    pub reclaimable_only_authoritative_bytes: u64,
    /// Resident catalog owner footprint, including canonical nested conventions.
    pub catalog_owner_footprint_bytes: u64,
    /// Root allocation union plus catalog footprint; not physical heap usage.
    pub authoritative_owner_footprint_bytes: u64,
}

/// Retention census and live branch sharing at one settled publication epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationalRetainedStorageSharingObservation {
    pub retained: RelationalRetainedStorageObservation,
    /// Live branch heads counted once per branch, excluding the commit catalog.
    pub logical_current_root_authoritative_bytes: u64,
    /// Live branch heads deduplicated by allocation identity, excluding the commit catalog.
    pub unique_current_root_authoritative_bytes: u64,
}

impl RelationalRuntime {
    /// Inspect live roots, retained-owner rows and the immutable catalog without
    /// loading cold payloads. PublicationBusy defers an in-flight/unsettled
    /// cutover; OwnerInventory preserves cold or unlinked-owner refusal. No
    /// failure returns a partial observation. Run outside ordinary timing.
    pub fn observe_retained_storage(
        &self,
    ) -> Result<RelationalRetainedStorageObservation, RelationalRetainedStorageInspectionDenial>
    {
        self.history
            .canonical_checkpoint_gate()
            .with_settled_publication_snapshot(|| {
                let retired = self.history.retired_root_storage_inventory();
                let current = self.history.current_root_storage_inventory();
                inventory(self, &current, &retired)
                    .map_err(RelationalRetainedStorageInspectionDenial::OwnerInventory)
            })
            .ok_or(RelationalRetainedStorageInspectionDenial::PublicationBusy)?
    }

    /// The load-free retention census plus a per-branch logical byte total.
    pub fn observe_retained_storage_with_sharing(
        &self,
    ) -> Result<
        RelationalRetainedStorageSharingObservation,
        RelationalRetainedStorageInspectionDenial,
    > {
        use RelationalRetainedStorageInspectionDenial as Denial;
        self.history
            .canonical_checkpoint_gate()
            .with_settled_publication_snapshot(|| {
                // Capture retention eligibility before taking diagnostic root references.
                let retired = self.history.retired_root_storage_inventory();
                let current = self.history.current_root_storage_inventory();
                let retained =
                    inventory(self, &current, &retired).map_err(Denial::OwnerInventory)?;
                let mut sharing = RelationalAuthoritativeAllocationAccounting::default();
                for root in &current {
                    sharing
                        .observe_root(self.runtime_instance_id(), root)
                        .map_err(Denial::OwnerInventory)?;
                }
                Ok(RelationalRetainedStorageSharingObservation {
                    retained,
                    logical_current_root_authoritative_bytes: sharing
                        .logical_bytes()
                        .map_err(Denial::OwnerInventory)?,
                    unique_current_root_authoritative_bytes: sharing
                        .unique_bytes()
                        .map_err(Denial::OwnerInventory)?,
                })
            })
            .ok_or(Denial::PublicationBusy)?
    }
}

fn inventory(
    runtime: &RelationalRuntime,
    current: &[Arc<RelationalBranchRoot>],
    retired: &[worth_relational_branch::internal_port::history::retention::RelationalRetiredRootStorageSnapshot],
) -> Result<RelationalRetainedStorageObservation, RelationalBranchSharingInspectionDenial> {
    let catalog = runtime
        .history
        .commit_artifacts()
        .into_iter()
        .map(|artifact| (artifact.commit_id(), artifact))
        .collect::<BTreeMap<_, _>>();
    let mut accounting = RelationalAuthoritativeAllocationAccounting::profiled_census();
    let mut seen_roots = BTreeSet::new();
    for root in current {
        observe_root(runtime, root, &catalog, &mut seen_roots, &mut accounting)?;
    }
    let current_roots = seen_roots.len();
    let current_bytes = accounting.unique_bytes()?;
    for entry in retired.iter().filter(|entry| !entry.reclaimable) {
        observe_root(
            runtime,
            &entry.root,
            &catalog,
            &mut seen_roots,
            &mut accounting,
        )?;
    }
    let held_roots = seen_roots.len() - current_roots;
    let held_bytes = accounting.unique_bytes()? - current_bytes;
    for entry in retired.iter().filter(|entry| entry.reclaimable) {
        observe_root(
            runtime,
            &entry.root,
            &catalog,
            &mut seen_roots,
            &mut accounting,
        )?;
    }
    let reclaimable_roots = seen_roots.len() - current_roots - held_roots;
    let root_bytes = accounting.unique_bytes()?;
    for artifact in catalog.values() {
        accounting.observe_commit_allocation(runtime.runtime_instance_id(), artifact, 0)?;
    }
    let total = accounting.unique_bytes()?;
    Ok(RelationalRetainedStorageObservation {
        work: accounting.census_work().clone(),
        current_roots,
        held_roots,
        reclaimable_roots,
        catalog_artifacts: catalog.len(),
        current_root_authoritative_bytes: current_bytes,
        held_history_only_authoritative_bytes: held_bytes,
        reclaimable_only_authoritative_bytes: root_bytes - current_bytes - held_bytes,
        catalog_owner_footprint_bytes: total - root_bytes,
        authoritative_owner_footprint_bytes: total,
    })
}

fn observe_root(
    runtime: &RelationalRuntime,
    root: &Arc<RelationalBranchRoot>,
    catalog: &BTreeMap<CommitId, Arc<RelationalCommitArtifact>>,
    seen: &mut BTreeSet<u64>,
    accounting: &mut RelationalAuthoritativeAllocationAccounting,
) -> Result<(), RelationalBranchSharingInspectionDenial> {
    if !seen.insert(root.metadata_allocation_observation().owner_id) {
        return Ok(());
    }
    accounting.observe_census_root(runtime.runtime_instance_id(), root)?;
    if let Some(commit) = root.commit_id() {
        let artifact = catalog
            .get(&commit)
            .ok_or(RelationalBranchSharingInspectionDenial::RootUnavailable)?;
        // Semantic equality cannot stand for physical canonical-envelope custody.
        if !artifact.links_root(root) {
            return Err(RelationalBranchSharingInspectionDenial::RootUnavailable);
        }
    }
    Ok(())
}
