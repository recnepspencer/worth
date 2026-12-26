//! Eager recovery repair, in durability order after the epoch is published.

use worth_id::{usize_to_u64, HomeId, RecoveryEpoch};

use crate::blob::recover::BlobRepair;
use crate::manifest::{Manifest, MANIFEST_NAME};
use crate::media::sync_full;
use crate::pages::{index_arena, index_name, parse_arena_file};
use crate::recovery::scan::{TailRepair, WalScan};
use crate::wal::{create_segment, Segment, WalTip, SEGMENT_HEADER_BYTES, WAL_DIR};
use crate::{Error, Media};

/// Publish the epoch and cut, then repair in durability order: the torn
/// tail, retired segments, unpublished page indexes and blob files.
pub(super) fn publish(
    media: &dyn Media,
    previous: Manifest,
    scan: &WalScan,
    epoch: RecoveryEpoch,
    (indexes, repairs): (&FoundIndexes, Vec<BlobRepair>),
) -> Result<(Manifest, (WalTip, u64)), Error> {
    if let Some(segment) = scan.chain.last() {
        sync_full(media, &segment.name())?;
        // A process may have exited after syncing the header but before
        // persisting its name. Even an empty retained tip will serve appends.
        media.sync_namespace(WAL_DIR)?;
    }
    if previous.page_index == 0 && !indexes.published {
        media.atomic_replace(&index_name(0), &[])?;
    }
    let manifest = Manifest {
        epoch: epoch.get(),
        recovery_cut: scan.last_lsn,
        durable_through: scan.last_lsn,
        ..previous
    };
    media.atomic_replace(MANIFEST_NAME, &manifest.encode()?)?;
    let tip = repair_tail(media, manifest.home, scan)?;
    for &index in &scan.stale {
        media.remove(
            &Segment {
                index,
                first_lsn: 0,
            }
            .name(),
        )?;
    }
    for name in &indexes.unpublished {
        media.remove(name)?;
    }
    for repair in repairs {
        repair.apply(media)?;
    }
    Ok((manifest, tip))
}

/// Cuts the torn tail (only after the epoch reservation is durable) and
/// makes sure an active segment exists.
pub(crate) fn repair_tail(
    media: &dyn Media,
    home: HomeId,
    scan: &WalScan,
) -> Result<(WalTip, u64), Error> {
    // A clean or cut tail keeps the scanned last segment active; a created
    // one follows every scanned segment.
    let sealed_before_last = || {
        scan.chain
            .split_last()
            .map(|(_, sealed)| sealed.to_vec())
            .unwrap_or_default()
    };
    let (sealed, active, active_len, truncated) = match scan.repair {
        TailRepair::Clean { segment } => (sealed_before_last(), segment, scan.active_len, 0),
        TailRepair::Truncate {
            segment,
            valid_end,
            len,
        } => {
            media.truncate(&segment.name(), valid_end)?;
            (sealed_before_last(), segment, valid_end, len - valid_end)
        }
        TailRepair::Recreate { index } | TailRepair::Create { index } => {
            let segment = Segment {
                index,
                first_lsn: scan.last_lsn + 1,
            };
            if matches!(scan.repair, TailRepair::Recreate { .. }) {
                media.remove(&segment.name())?;
            }
            create_segment(media, home, segment)?;
            (
                scan.chain.clone(),
                segment,
                usize_to_u64(SEGMENT_HEADER_BYTES),
                0,
            )
        }
    };
    Ok((
        WalTip {
            ends: Default::default(),
            sealed,
            active,
            active_len,
            last_lsn: scan.last_lsn,
        },
        truncated,
    ))
}

/// The page index files an open finds.
#[derive(Default)]
pub(crate) struct FoundIndexes {
    /// Whether the index the manifest names exists.
    pub(crate) published: bool,
    /// Other indexes and unreferenced CoW arena files, which no snapshot reader shares: deleted.
    pub(crate) unpublished: Vec<String>,
    /// Replaced indexes a snapshot reader still shares: kept.
    pub(crate) shared: Vec<String>,
}

pub(crate) fn find_indexes(
    media: &dyn Media,
    manifest: &Manifest,
    current_arena: Option<u64>,
) -> Result<FoundIndexes, Error> {
    let current = index_name(manifest.page_index);
    let mut found = FoundIndexes::default();
    let mut arena_files: Vec<(String, u64)> = Vec::new();
    for file in media.list("pages")? {
        let name = format!("pages/{file}");
        if name == current {
            found.published = true;
        } else if file.starts_with("index-") {
            match media.exclude_readers(&name)? {
                Some(_) => found.unpublished.push(name),
                None => found.shared.push(name),
            }
        } else if let Some(arena) = parse_arena_file(&file) {
            arena_files.push((name, arena));
        }
    }
    if !arena_files.is_empty() {
        let mut live_arenas = std::collections::BTreeSet::new();
        if let Some(arena) = current_arena
            && arena != 0
        {
            live_arenas.insert(arena);
        } else if manifest.page_index != 0
            && found.published
            && let Some(arena) = index_arena(media, &current)?
            && arena != 0
        {
            live_arenas.insert(arena);
        }
        for shared in &found.shared {
            if let Some(arena) = index_arena(media, shared)?
                && arena != 0
            {
                live_arenas.insert(arena);
            }
        }
        for (name, arena) in arena_files {
            if !live_arenas.contains(&arena) {
                found.unpublished.push(name);
            }
        }
    }
    Ok(found)
}

/// The empty tip a deferred reservation must still sync, header and name.
/// A tip holding frames was created, its name synced, before its first
/// append. An empty tip may come from a roll or a recovery that exited
/// between its header sync and its name sync. Only the successor a
/// checkpoint sealed before publishing it is certain: recreating it would
/// first have advanced the recovery cut to the checkpoint.
pub(crate) fn unsealed(previous: &Manifest, tip: Segment, last: u64) -> Option<Segment> {
    let sealed = previous.recovery_cut < previous.checkpoint_lsn
        && previous.wal_first_segment == tip.index
        && previous.checkpoint_lsn.checked_add(1) == Some(tip.first_lsn);
    (tip.first_lsn > last && !sealed).then_some(tip)
}
