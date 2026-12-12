//! Inspect the image under lock, reserve an epoch after admission, then repair.
//!
//! The order is the point. Recovery finds the WAL's valid prefix, makes it
//! durable, and then durably reserves the next recovery epoch together with
//! the recovery cut (the prefix's last LSN) in the manifest. Only after that
//! does it truncate the torn tail. A crash anywhere in this sequence leaves a
//! manifest whose epoch is at least the one any later frame will carry, so a
//! second recovery finds the same prefix and reserves a fresh epoch again:
//! no `(epoch, LSN)` stamp is ever issued for two different records.

mod reader;
pub(crate) mod scan;
pub(crate) use scan::scan as scan_log;

pub use reader::RecoveryReader;

use worth_id::{usize_to_u64, HomeId, RecoveryEpoch, Stamp};

use crate::manifest::{Manifest, MANIFEST_NAME};
use crate::media::{read_all, sync_full, FusedMedia};
use crate::pages::{index_name, PageTable};
use crate::recovery::scan::{TailRepair, WalScan};
use crate::wal::{create_segment, segment_name, Segment, WalTip, SEGMENT_HEADER_BYTES, WAL_DIR};
use crate::{DirectoryMode, Error, Lsn, Media, PageRef};

/// One record the WAL held beyond the last checkpoint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveredRecord {
    pub(crate) lsn: Lsn,
    pub(crate) stamp: Stamp,
    pub(crate) payload: Vec<u8>,
}

impl From<crate::wal::DecodedFrame<'_>> for RecoveredRecord {
    fn from(frame: crate::wal::DecodedFrame<'_>) -> Self {
        Self {
            lsn: Lsn::new(frame.lsn),
            stamp: Stamp::new(
                RecoveryEpoch::new(frame.epoch),
                worth_id::CommitSeq::new(frame.lsn),
            ),
            payload: frame.payload.to_vec(),
        }
    }
}

impl RecoveredRecord {
    pub fn lsn(&self) -> Lsn {
        self.lsn
    }

    /// The stamp the record was committed with.
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// What one recovery found and did.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryReport {
    /// The epoch this open reserved; every commit it issues carries it.
    pub epoch: RecoveryEpoch,
    /// The last valid LSN found: new commits continue after it.
    pub recovery_cut: Lsn,
    pub checkpoint_lsn: Lsn,
    pub segments_scanned: usize,
    pub frames_scanned: usize,
    /// Steps of the verified frame-span scan (at most frames + segments).
    pub scan_steps: usize,
    /// Bytes of torn tail cut from the last segment.
    pub truncated_bytes: u64,
}

/// What an upper layer rebuilds its state from after an open.
#[derive(Debug)]
pub struct Recovery {
    pub(crate) roots: Vec<PageRef>,
    pub(crate) records: Vec<RecoveredRecord>,
    pub(crate) report: RecoveryReport,
}

impl Recovery {
    /// The page roots the last checkpoint published.
    pub fn roots(&self) -> &[PageRef] {
        &self.roots
    }

    /// The records after the last checkpoint, in LSN order.
    pub fn records(&self) -> &[RecoveredRecord] {
        &self.records
    }

    pub fn into_records(self) -> Vec<RecoveredRecord> {
        self.records
    }

    pub fn report(&self) -> RecoveryReport {
        self.report
    }
}

/// Everything the open sequence hands to the new store.
pub(crate) struct Recovered {
    pub(crate) manifest: Manifest,
    pub(crate) tip: WalTip,
    pub(crate) recovery: Recovery,
}

fn admitted_manifest(
    media: &FusedMedia,
    home: HomeId,
    floor: Option<Stamp>,
    mode: Option<DirectoryMode>,
) -> Result<Manifest, Error> {
    let existing = mode == Some(DirectoryMode::ExistingOnly);
    let previous = match (existing || media.stat(MANIFEST_NAME)?.is_some(), floor) {
        (true, None) if mode == Some(DirectoryMode::CreateOnly) => {
            return Err(Error::DirectoryOccupied)
        }
        (true, None) => Manifest::decode(&read_all(media, MANIFEST_NAME)?)?,
        (true, Some(_)) => return Err(Error::SeedOverHistory),
        (false, None) => Manifest::fresh(home),
        (false, Some(floor)) => Manifest::above(home, floor),
    };
    if previous.role() != crate::StoreRole::Standalone {
        return Err(Error::InvalidConfig {
            reason: "a cluster voter requires a voter open",
        });
    }
    if previous.replica.is_some() {
        return Err(Error::ReplicaRole);
    }
    if previous.home != home {
        return Err(Error::ForeignHome {
            expected: home,
            found: previous.home,
        });
    }
    Ok(previous)
}

/// The valid prefix and proposed epoch, private until admission succeeds.
pub(crate) struct PendingRecovery {
    previous: Manifest,
    scan: WalScan,
    pub(crate) epoch: RecoveryEpoch,
}

/// Only a successful rebuild can turn a scan into permission to repair.
/// Neither the scan nor the permission survives this open.
struct AdmittedRepair(PendingRecovery);

impl PendingRecovery {
    pub(crate) fn reader(
        &self,
        pages: &crate::PagedNodeStore,
        blobs: &crate::BlobStore,
    ) -> RecoveryReader {
        RecoveryReader::new(&self.previous, pages, blobs)
    }
    pub(crate) fn admit<T, E: From<Error>>(
        self,
        media: &dyn Media,
        reader: RecoveryReader,
        rebuild: impl FnOnce(RecoveryReader, &[PageRef], &[RecoveredRecord]) -> Result<T, E>,
    ) -> Result<(Recovered, T), E> {
        let value = rebuild(reader, &self.previous.roots, &self.scan.records)?;
        Ok((reserve(media, AdmittedRepair(self))?, value))
    }
}

/// Read the locked image without repairing it. With a `floor`,
/// the media must be empty and the log resumes strictly above the floor.
pub(crate) fn inspect(
    media: &FusedMedia,
    home: HomeId,
    floor: Option<Stamp>,
    mode: Option<DirectoryMode>,
) -> Result<(PendingRecovery, PageTable), Error> {
    let previous = admitted_manifest(media, home, floor, mode)?;
    let scan = scan::scan(media, &previous)?;
    // An interrupted initialization may have reserved an epoch and
    // written a segment header without ever committing a home.
    if mode == Some(DirectoryMode::ExistingOnly)
        && previous.roots.is_empty()
        && scan.records.is_empty()
    {
        return Err(Error::NotFound {
            name: "committed home".into(),
        });
    }
    let table = load_pages(media, &previous)?;
    let epoch = RecoveryEpoch::new(previous.epoch).next()?;
    Ok((
        PendingRecovery {
            previous,
            scan,
            epoch,
        },
        table,
    ))
}

/// Make the accepted prefix durable before publishing its cut. Only the
/// durable reservation permits repair, retirement and further appends.
fn reserve(media: &dyn Media, AdmittedRepair(pending): AdmittedRepair) -> Result<Recovered, Error> {
    let PendingRecovery {
        previous,
        mut scan,
        epoch,
    } = pending;
    let mut manifest = Manifest {
        epoch: epoch.get(),
        recovery_cut: scan.last_lsn,
        ..previous
    };
    let (tip, truncated_bytes) = reserve_wal(media, &mut manifest, &mut scan)?;
    remove_unpublished_indexes(media, &manifest)?;
    let report = RecoveryReport {
        epoch,
        recovery_cut: Lsn::new(scan.last_lsn),
        checkpoint_lsn: Lsn::new(manifest.checkpoint_lsn),
        segments_scanned: scan.chain.len(),
        frames_scanned: scan.frames_scanned,
        scan_steps: scan.scan_steps,
        truncated_bytes,
    };
    let recovery = Recovery {
        roots: manifest.roots.clone(),
        records: scan.records,
        report,
    };
    Ok(Recovered {
        manifest,
        tip,
        recovery,
    })
}

/// Common ordering for an admitted standalone or voter prefix. A visible
/// rename can still roll back on power loss. Even a manifest read at open
/// must be durably replaced before deleting any bytes its predecessor needs.
/// The voter commit point is independent of this physical recovery cut.
pub(crate) fn reserve_wal(
    media: &dyn Media,
    manifest: &mut Manifest,
    scan: &mut WalScan,
) -> Result<(WalTip, u64), Error> {
    if let Some(segment) = scan.chain.last() {
        sync_full(media, &segment.name())?;
        // A process may have exited after syncing the header but before
        // persisting its name. Even an empty retained tip will serve appends.
        media.sync_namespace(WAL_DIR)?;
    }
    manifest.durable_through = scan.last_lsn;
    media.atomic_replace(MANIFEST_NAME, &manifest.encode()?)?;

    let (mut tip, truncated) = repair_tail(media, manifest.home, scan)?;
    tip.ends = std::mem::take(&mut scan.ends);
    for &index in &scan.stale {
        media.remove(&segment_name(index))?;
    }
    if let Some(voter) = manifest.voter.as_deref_mut()
        && voter.pending_trim.is_some()
    {
        // A failed clear can leave either manifest. Both must describe a
        // fully repaired log, including the names of any removed segments.
        sync_full(media, &tip.active.name())?;
        media.sync_namespace(WAL_DIR)?;
        voter.pending_trim = None;
        media.atomic_replace(MANIFEST_NAME, &manifest.encode()?)?;
    }
    Ok((tip, truncated))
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

/// Decode the published index before reserving the epoch. A broken
/// index must not advance the manifest or discard other indexes.
pub(crate) fn load_pages(media: &dyn Media, manifest: &Manifest) -> Result<PageTable, Error> {
    if manifest.page_index == 0 {
        return Ok(PageTable::default());
    }
    let current = index_name(manifest.page_index);
    PageTable::decode_index(&current, &read_all(media, &current)?)
}

fn remove_unpublished_indexes(media: &dyn Media, manifest: &Manifest) -> Result<(), Error> {
    let current = index_name(manifest.page_index);
    for file in media.list("pages")? {
        let name = format!("pages/{file}");
        if file.starts_with("index-") && name != current {
            media.remove(&name)?;
        }
    }
    Ok(())
}
