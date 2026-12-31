//! Inspect the image under lock, reserve an epoch after admission, then repair.
//!
//! The order is the point. Recovery finds the WAL's valid prefix, makes it
//! durable, and then durably reserves the next recovery epoch together with
//! the recovery cut (the prefix's last LSN) in the manifest. Only after that
//! does it truncate the torn tail. A crash anywhere in this sequence leaves a
//! manifest whose epoch is at least the one any later frame will carry, so a
//! second recovery finds the same prefix and reserves a fresh epoch again:
//! no `(epoch, LSN)` stamp is ever issued for two different records.
//!
//! An admitted image that needs no repair (the durable prefix ends where
//! the manifest says, with nothing torn, stale or unpublished, and no blob
//! repair beyond a sync) may defer the reservation to the first write
//! (see `manifest::reserve`): such an open writes nothing at all.

mod reader;
mod repair;
pub(crate) mod scan;
pub(crate) use repair::{find_indexes, repair_tail};
use repair::{publish, unsealed};
pub(crate) use scan::scan as scan_log;

pub use reader::RecoveryReader;

use worth_id::{HomeId, RecoveryEpoch, Stamp};

use crate::blob::recover::BlobRepair;
use crate::manifest::{read_tail, Deferred, Manifest, TailWriter, MANIFEST_NAME};
use crate::media::{read_all, FusedMedia};
use crate::pages::{index_name, PageTable};
use crate::recovery::scan::{TailRepair, WalScan};
use crate::wal::WalTip;
use crate::{DirectoryMode, Error, Lsn, Media, PageRef};

/// One record the WAL held beyond the last checkpoint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveredRecord {
    pub(crate) lsn: Lsn,
    pub(crate) stamp: Stamp,
    pub(crate) payload: Vec<u8>,
}

impl From<crate::wal::DecodedRecord<'_>> for RecoveredRecord {
    fn from(frame: crate::wal::DecodedRecord<'_>) -> Self {
        Self {
            lsn: Lsn::new(frame.lsn),
            stamp: Stamp::new(
                RecoveryEpoch::new(frame.epoch),
                worth_id::CommitSeq::new(frame.lsn),
            ),
            payload: frame.payload.into_owned(),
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
    /// Physical frames the span scan walked: a chunked record counts each of
    /// its frames, so this may exceed the records recovered.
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
    /// The reservation a clean image still owes, when deferred.
    pub(crate) deferred: Option<Deferred>,
    pub(crate) tail: TailWriter,
    /// Replaced page indexes snapshot readers still share.
    pub(crate) shared_indexes: Vec<String>,
}

fn admitted_manifest(
    media: &FusedMedia,
    home: HomeId,
    floor: Option<Stamp>,
    mode: Option<DirectoryMode>,
) -> Result<(Manifest, TailWriter), Error> {
    let existing = mode == Some(DirectoryMode::ExistingOnly);
    let (mut previous, existed) = match (existing || media.stat(MANIFEST_NAME)?.is_some(), floor) {
        (true, None) if mode == Some(DirectoryMode::CreateOnly) => {
            return Err(Error::DirectoryOccupied)
        }
        (true, None) => (Manifest::decode(&read_all(media, MANIFEST_NAME)?)?, true),
        (true, Some(_)) => return Err(Error::SeedOverHistory),
        (false, None) => (Manifest::fresh(home), false),
        (false, Some(floor)) => (Manifest::above(home, floor), false),
    };
    previous = validate_manifest(previous, home)?;
    let tail = if existed {
        let (watermark, preallocated) = read_tail(media, previous.home, previous.epoch)?;
        if let Some(wm) = watermark {
            previous.durable_through = previous.durable_through.max(wm.durable_through);
            TailWriter::new(wm.seq, preallocated)
        } else {
            TailWriter::new(0, preallocated)
        }
    } else {
        TailWriter::default()
    };
    Ok((previous, tail))
}

pub(crate) fn validate_manifest(previous: Manifest, home: HomeId) -> Result<Manifest, Error> {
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
    tail: TailWriter,
    scan: WalScan,
    arena: Option<u64>,
    pub(crate) epoch: RecoveryEpoch,
}

/// Only a successful rebuild can turn a scan into permission to repair.
/// Neither the scan nor the permission survives this open.
struct AdmittedRepair {
    pending: PendingRecovery,
    repairs: Vec<BlobRepair>,
    may_defer: bool,
}

impl PendingRecovery {
    /// Include installation in the existing atomic epoch publication.
    /// A clean legacy open defers publication until its first write,
    /// exactly like the epoch. A refused admission writes nothing.
    pub(crate) fn install_birth_key(&mut self, config: &crate::StoreConfig) -> Result<(), Error> {
        if self.previous.birth_key.is_none()
            && let Some(make) = &config.birth_source
        {
            self.previous.birth_key = Some(make()?);
        }
        Ok(())
    }

    pub(crate) fn reader(
        &self,
        pages: &crate::PagedNodeStore,
        blobs: &crate::BlobStore,
    ) -> RecoveryReader {
        RecoveryReader::new(&self.previous, pages, blobs)
    }
    /// Rebuild, then reserve and repair. With `may_defer`, a clean image
    /// keeps its reservation and deferrable blob syncs for the first write.
    pub(crate) fn admit<T, E: From<Error>>(
        self,
        media: &dyn Media,
        reader: RecoveryReader,
        (repairs, may_defer): (Vec<BlobRepair>, bool),
        rebuild: impl FnOnce(RecoveryReader, &[PageRef], &[RecoveredRecord]) -> Result<T, E>,
    ) -> Result<(Recovered, T), E> {
        let value = rebuild(reader, &self.previous.roots, &self.scan.records)?;
        let admitted = AdmittedRepair {
            pending: self,
            repairs,
            may_defer,
        };
        Ok((reserve(media, admitted)?, value))
    }
}

/// Read the locked image without repairing it. With a `floor`,
/// the media must be empty and the log resumes strictly above the floor.
pub(crate) fn inspect(
    media: &FusedMedia,
    home: HomeId,
    floor: Option<Stamp>,
    mode: Option<DirectoryMode>,
    envelope: crate::StorageBudgetEnvelope,
) -> Result<(PendingRecovery, PageTable), Error> {
    let (previous, tail) = admitted_manifest(media, home, floor, mode)?;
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
    let table = load_pages(media, &previous, envelope)?;
    let arena = table.arena();
    let epoch = RecoveryEpoch::new(previous.epoch).next()?;
    Ok((
        PendingRecovery {
            previous,
            tail,
            scan,
            arena,
            epoch,
        },
        table,
    ))
}

/// Make the accepted prefix durable before publishing its cut. Only the
/// durable reservation permits repair, retirement and further appends.
fn reserve(media: &dyn Media, admitted: AdmittedRepair) -> Result<Recovered, Error> {
    let AdmittedRepair {
        pending,
        repairs,
        may_defer,
    } = admitted;
    let PendingRecovery {
        previous,
        mut tail,
        scan,
        arena,
        epoch,
    } = pending;
    let indexes = find_indexes(media, &previous, arena)?;
    let clean = match scan.repair {
        TailRepair::Clean { segment } => Some(segment),
        TailRepair::Truncate { .. } | TailRepair::Recreate { .. } | TailRepair::Create { .. } => {
            None
        }
    }
    .filter(|_| {
        may_defer
            && !(previous.roots.is_empty() && scan.records.is_empty())
            && scan.last_lsn == previous.durable_through
            && scan.stale.is_empty()
            && indexes.published
            && indexes.unpublished.is_empty()
            && repairs.iter().all(BlobRepair::deferrable)
    });
    let (manifest, (mut tip, truncated_bytes), deferred) = match clean {
        Some(segment) => {
            // A clean tail needs no repair: this only names the tip.
            let tip = repair_tail(media, previous.home, &scan)?;
            let deferred = Deferred {
                epoch: epoch.get(),
                last: scan.last_lsn,
                unsealed: unsealed(&previous, segment, scan.last_lsn),
                repairs,
            };
            (previous, tip, Some(deferred))
        }
        None => {
            let (manifest, tip) = publish(media, previous, &scan, epoch, (&indexes, repairs))?;
            tail.reset_for_epoch();
            (manifest, tip, None)
        }
    };
    tip.ends = scan.ends;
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
        deferred,
        tail,
        shared_indexes: indexes.shared,
    })
}

/// Open the published index lazily before reserving the epoch. A broken
/// index header or root table must not advance the manifest or discard other indexes.
pub(crate) fn load_pages(
    media: &dyn Media,
    manifest: &Manifest,
    envelope: crate::StorageBudgetEnvelope,
) -> Result<PageTable, Error> {
    if manifest.page_index == 0 {
        return Ok(PageTable::default());
    }
    let current = index_name(manifest.page_index);
    PageTable::open_index(
        media,
        current,
        manifest.home,
        manifest.page_index,
        &manifest.roots,
        envelope,
    )
}
