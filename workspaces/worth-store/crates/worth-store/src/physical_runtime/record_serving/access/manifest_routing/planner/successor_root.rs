//! The successor root manifest one routing publication commits.
//!
//! The incremental rewrite and the capacity rebuild route the same commit
//! differently but publish the same successor: only the routing root, the
//! record count and the next free block come from the routing they built;
//! every other field follows from the current root and the request.

use worth_store_physical_format::{DurablePhysicalRootManifest, ManifestBlockReference};

use super::latest_publication::{surviving_directory_binding, surviving_latest_publication};
use super::{ManifestLookupFailure, RootManifestUpdateRequest};

/// What a routing build contributes to its successor root.
pub(super) struct SuccessorRouting {
    pub(super) routing_root: Option<ManifestBlockReference>,
    pub(super) record_count: u64,
    pub(super) next_block: u64,
}

/// Admits the successor of `current` that publishes `routing` for `request`.
/// A record anchor advance the current table refuses, or a root the builder
/// refuses, is `Damaged`.
pub(super) fn successor_root(
    current: &DurablePhysicalRootManifest,
    request: &RootManifestUpdateRequest<'_>,
    routing: SuccessorRouting,
) -> Result<DurablePhysicalRootManifest, ManifestLookupFailure> {
    let derived_updates = &request.derived_updates;
    let release_head_effect = request.release_head_effect;
    let anchors = derived_updates
        .successor_record_anchors(current.record_anchors())
        .ok_or(ManifestLookupFailure::Damaged)?;
    let root = DurablePhysicalRootManifest::builder(
        request.successor_generation,
        current.tree_identity(),
        request.successor_capacity,
        request.free_space_checksum,
    )
    .record_count(routing.record_count)
    .next_block(routing.next_block)
    .next_segment_block(request.next_segment_block)
    .next_release_custody_head_block(
        release_head_effect.map_or(current.next_release_custody_head_block(), |transition| {
            transition.result_next_block()
        }),
    )
    .routing_root(routing.routing_root)
    .release_custody_head_root(
        release_head_effect.map_or(current.release_custody_head_root(), |transition| {
            Some(transition.result_root())
        }),
    )
    .segment_root(request.segment_root)
    .free_space_root(request.free_space_root)
    .tier_epoch_anchor(current.tier_epoch_anchor())
    .latest_blob_publication(surviving_latest_publication(
        current.latest_blob_publication(),
        derived_updates.latest_blob_publication,
        request.drops,
    ))
    .latest_blob_quarantine(
        derived_updates
            .latest_blob_quarantine
            .or(current.latest_blob_quarantine()),
    )
    .derived_family_directory(surviving_directory_binding(
        current.derived_family_directory(),
        derived_updates.directory,
        request.drops,
    ))
    .last_inline_record(request.last_inline_record)
    .last_inline_segment(request.last_inline_segment)
    .record_anchors(anchors)
    .admit()
    .ok_or(ManifestLookupFailure::Damaged)?;
    Ok(if current.requires_maintenance_protocol() {
        root.with_maintenance_protocol()
    } else {
        root
    })
}
