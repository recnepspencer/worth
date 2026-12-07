//! Seal managed Source material as `CHK32` managed-index entries.
//!
//! Each artifact is chunked as soon as its provider encodes it and dropped
//! before the next is encoded. A chunk the destination already selects is
//! carried; a streamed placement hands every other chunk to the destination
//! at once, so the capture holds one artifact and one chunk at a time. Prior
//! entries the capture did not reopen are carried by locator, without a read.
//!
//! Only roots a live branch currently selects are encoded. A root an external
//! hold retains at an earlier position would cost a full index image per
//! position; a reader that later selects such a position rebuilds its index
//! from the Source instead.
use super::super::checkpoint_components::CapturedCompleteComponents;
use super::branches::BranchImages;
use crate::durability::data::{
    RelationalCheckpointArtifactPolicy, RelationalCheckpointManifest, RelationalCheckpointMember,
    RelationalIsolatedMemberPlacement, RelationalManagedIndexCheckpointEntry as Entry,
};
use crate::durability::derived_index_artifacts::managed_position::position;
use crate::durability::log::native_checkpoint_codec::managed_index_chunks::{
    emit_chunks, MANAGED_INDEX_CHUNK_PAYLOAD_BYTES,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_execution::{ExecutionOrderedMap, ExecutionRequest};
use worth_relational_branch::internal_port::branch::basis_descriptor::RelationalBranchBasisDescriptor;
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;
use worth_relational_branch::internal_port::validation::candidate_source::image::checkpoint::{
    ManagedIndexCheckpointArtifact, ManagedIndexCheckpointPosition,
};
use worth_relational_contracts::internal_port::durability::data::native_checkpoint_capture_denial::{
    capture_stop, RelationalNativeCheckpointCaptureDenial as Denial,
};
use worth_relational_contracts::internal_port::identity::data::EntityId;
use worth_relational_contracts::internal_port::durability::data::recovery_errors::{
    DurabilityError, RecoveryFailureClass,
};
use worth_relational_contracts::internal_port::durability::data::recovery_stop::{
    map_stop, RelationalRecoveryStop as Stop,
};
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator as Locator;

type Members = ExecutionOrderedMap<Locator, RelationalCheckpointMember>;
type EntryKey = ([u8; 32], EntityId, [u8; 32]);

/// Every managed-index entry of the next checkpoint, its chunk members
/// added to `members`.
pub(super) fn capture(
    components: &CapturedCompleteComponents,
    branches: &BranchImages,
    prior: Option<&RelationalCheckpointManifest>,
    placement: &RelationalCheckpointArtifactPolicy<'_>,
    isolated: &mut RelationalIsolatedMemberPlacement<'_>,
    members: &mut Members,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Vec<Entry>, Denial> {
    let current = placement.current_members().unwrap_or_default();
    let mut entries = Vec::new();
    // One entry per identity: a reader takes the first, so a repeat is
    // neither encoded nor staged.
    let mut identities = BTreeSet::new();
    for (basis, root) in live_observations(components, branches) {
        let Some(image) = root.managed_source_image.for_branch(basis.branch_id()) else {
            continue;
        };
        let image = image
            .selected_source_image()
            .map_err(|cause| failure(format!("{cause:?}")))?;
        let Some(position) = position(basis, root.schema_authority().schema_version())
            .map_err(|cause| failure(cause.to_string()))?
        else {
            continue;
        };
        image.visit_checkpoint_artifacts(execution, &position, failure, |artifact| {
            if !identities.insert((
                artifact.program,
                artifact.scope,
                artifact.position.branch_lineage,
            )) {
                return Ok(());
            }
            let chunks = place_artifact(&artifact, &current, isolated, members, execution)?;
            entries.try_reserve(1).map_err(|_| allocation())?;
            entries.push(Entry {
                program: artifact.program,
                scope: artifact.scope,
                position: artifact.position,
                chunks,
            });
            Ok(())
        })?;
    }
    if let Some(prior) = prior {
        let live = live_positions(components, branches)?;
        carry_unopened(
            &prior.managed_indexes,
            &live,
            &current,
            &mut entries,
            members,
            execution,
        )?;
    }
    Ok(entries)
}

/// Chunks one artifact and records each chunk member: carried when the
/// destination already selects it, otherwise placed as `isolated` directs.
fn place_artifact(
    artifact: &ManagedIndexCheckpointArtifact,
    current: &BTreeSet<Locator>,
    isolated: &mut RelationalIsolatedMemberPlacement<'_>,
    members: &mut Members,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Vec<Locator>, Denial> {
    let mut chunks = Vec::new();
    let mut refused = false;
    let emitted = emit_chunks(
        artifact,
        MANAGED_INDEX_CHUNK_PAYLOAD_BYTES,
        execution,
        |locator, bytes| {
            chunks.try_reserve(1).map_err(|_| capture_allocation())?;
            chunks.push(locator);
            if members.get(&locator).is_some() {
                return Ok(());
            }
            let member = if current.contains(&locator) {
                RelationalCheckpointMember::Carried { locator }
            } else {
                match isolated {
                    RelationalIsolatedMemberPlacement::Retained => {
                        RelationalCheckpointMember::New { locator, bytes }
                    }
                    RelationalIsolatedMemberPlacement::Streamed(sink) => {
                        sink.place(locator, bytes).map_err(|_| {
                            refused = true;
                            placement_refused()
                        })?;
                        RelationalCheckpointMember::Placed { locator }
                    }
                }
            };
            members
                .insert_cloned_native_for_request(&locator, &member, *execution)
                .map_err(map_stop)
        },
    );
    if refused {
        return Err(Denial::IsolatedMemberPlacement);
    }
    emitted.map_err(capture_stop)?;
    Ok(chunks)
}

/// Carries each prior entry [`carried`] selects, its chunks as carried
/// members, after the entries this capture encoded.
fn carry_unopened(
    prior: &[Entry],
    live: &BTreeMap<[u8; 32], ManagedIndexCheckpointPosition>,
    current: &BTreeSet<Locator>,
    entries: &mut Vec<Entry>,
    members: &mut Members,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    let covered = entries.iter().map(Entry::key).collect();
    for entry in carried(prior, covered, live, current) {
        execution
            .consult()
            .map_err(|cause| Denial::Request(cause.into()))?;
        for &locator in &entry.chunks {
            if members.get(&locator).is_none() {
                members
                    .insert_cloned_native_for_request(
                        &locator,
                        &RelationalCheckpointMember::Carried { locator },
                        *execution,
                    )
                    .map_err(|cause| capture_stop(map_stop(cause)))?;
            }
        }
        entries.try_reserve(1).map_err(|_| allocation())?;
        entries.push(entry.clone());
    }
    Ok(())
}

/// The prior entries the next checkpoint carries: each the destination still
/// selects whole, whose identity is not `covered` (encoded by this capture, or
/// carried already), at a live branch's exact current position. An entry for
/// a superseded root or a deleted branch is dropped, so the checkpoint no
/// longer pins its chunks, whether or not the capture encoded anything.
fn carried<'a>(
    prior: &'a [Entry],
    mut covered: BTreeSet<EntryKey>,
    live: &'a BTreeMap<[u8; 32], ManagedIndexCheckpointPosition>,
    current: &'a BTreeSet<Locator>,
) -> impl Iterator<Item = &'a Entry> {
    prior.iter().filter(move |entry| {
        !entry.chunks.is_empty()
            && entry.chunks.iter().all(|chunk| current.contains(chunk))
            && live.get(&entry.position.branch_lineage) == Some(&entry.position)
            && covered.insert(entry.key())
    })
}

/// The observed roots live branches currently select. History also observes
/// each branch's recent earlier roots; those are neither encoded nor carried.
fn live_observations<'a>(
    components: &'a CapturedCompleteComponents,
    branches: &'a BranchImages,
) -> impl Iterator<
    Item = (
        &'a RelationalBranchBasisDescriptor,
        &'a Arc<RelationalBranchRoot>,
    ),
> + 'a {
    components
        .observations()
        .filter(|(basis, _)| branches.is_current_component(basis))
}

/// Each live branch's exact current managed position, by lineage.
fn live_positions(
    components: &CapturedCompleteComponents,
    branches: &BranchImages,
) -> Result<BTreeMap<[u8; 32], ManagedIndexCheckpointPosition>, Denial> {
    let mut live = BTreeMap::new();
    for (basis, root) in live_observations(components, branches) {
        if let Some(position) = position(basis, root.schema_authority().schema_version())
            .map_err(|cause| failure(cause.to_string()))?
        {
            live.insert(position.branch_lineage, position);
        }
    }
    Ok(live)
}

fn failure(detail: String) -> Denial {
    DurabilityError::new(RecoveryFailureClass::CorruptCheckpoint, detail).into()
}
fn allocation() -> Denial {
    capture_stop(capture_allocation())
}
fn capture_allocation() -> Stop {
    Stop::Request(
        worth_relational_contracts::internal_port::execution::denial_cause::RelationalExecutionDenialCause::AllocationFailed,
    )
}
/// Stands in for the sink's refusal inside the encoder; the capture reports
/// `IsolatedMemberPlacement` instead.
fn placement_refused() -> Stop {
    DurabilityError::new(
        RecoveryFailureClass::ColdStorageUnavailable,
        "isolated member placement refused",
    )
    .into()
}

#[cfg(test)]
mod tests;
