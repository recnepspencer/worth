use super::{epoch, refused, ClusterStore};
use crate::little_endian::{LeReader, LeWriter};
use crate::manifest::Manifest;
use crate::recovery::{reserve_wal, scan_log};
use crate::wal::{strict_kind, Need, RecordPayload, WalTip, CLUSTER_FRAME};
use crate::{BlobId, BlobStore, ClusterConfig, Error, LogCoord, Media};
use std::collections::VecDeque;

use worth_id::{usize_to_u64, CommitSeq, RecoveryEpoch, Stamp};

pub(super) const ENVELOPE_BYTES: usize = 53;

/// One committed operation, with the authority and closure of this frame.
/// Followers can apply a batch even when it crosses election boundaries.
// v2-guard: plain-data
#[derive(Debug)]
pub struct CommittedEntry {
    pub point: LogCoord,
    pub barrier: bool,
    pub floor: u64,
    pub attachments: Vec<BlobId>,
    pub payload: Vec<u8>,
}

pub(crate) struct Entry<'a> {
    config: [u8; 32],
    pub(crate) term: u64,
    pub(super) floor: u64,
    barrier: bool,
    pub(super) dependencies: &'a [u8],
    pub(crate) payload: &'a [u8],
}

pub(super) fn encode(
    config: ClusterConfig,
    term: u64,
    floor: u64,
    barrier: bool,
    objects: &[BlobId],
    payload: &[u8],
) -> Result<Vec<u8>, Error> {
    let len = ENVELOPE_BYTES
        .saturating_add(objects.len().saturating_mul(32))
        .saturating_add(payload.len());
    if len > crate::kernel::MAX_FRAME_PAYLOAD {
        return Err(Error::TooLarge {
            bytes: usize_to_u64(len),
            limit: usize_to_u64(crate::kernel::MAX_FRAME_PAYLOAD),
        });
    }
    let mut w = LeWriter::with_capacity(len);
    w.bytes(&config.digest)
        .u64(term)
        .u64(floor)
        .u8(u8::from(barrier))
        .count(objects.len())?;
    for id in objects {
        w.bytes(&id.to_bytes());
    }
    w.bytes(payload);
    Ok(w.finish())
}
pub(crate) fn decode(bytes: &[u8]) -> Result<Entry<'_>, Error> {
    let mut r = LeReader::new("cluster frame", bytes);
    let config = r.array()?;
    let term = r.u64()?;
    let floor = r.u64()?;
    let barrier = match r.u8()? {
        0 => false,
        1 => true,
        _ => return Err(Error::ArchiveDiverged),
    };
    let count = r.count(32)?;
    let dependencies = r.take(count * 32)?;
    Ok(Entry {
        config,
        term,
        floor,
        barrier,
        dependencies,
        payload: r.rest(),
    })
}

fn extend(
    config: ClusterConfig,
    prev: LogCoord,
    bytes: &[u8],
    blobs: &BlobStore,
) -> Result<LogCoord, Error> {
    let entry = decode(bytes)?;
    for id in entry.dependencies.as_chunks::<32>().0 {
        blobs.verify_object(BlobId::from_bytes(*id))?;
    }
    coordinate(config, prev, bytes, entry)
}

// A durable frame already passed full closure validation at append/open.
// Check the exact WAL bytes on every match without streaming its blobs.
fn coordinate(
    config: ClusterConfig,
    prev: LogCoord,
    bytes: &[u8],
    entry: Entry<'_>,
) -> Result<LogCoord, Error> {
    if entry.config != config.digest
        || entry.term < prev.term
        || entry.barrier != (entry.term > prev.term)
        || entry.term <= u64::from(config.genesis.epoch_floor)
    {
        return Err(Error::ArchiveDiverged);
    }
    let lsn = prev.lsn.checked_add(1).ok_or(Error::Exhausted)?;
    let stamp = Stamp::new(RecoveryEpoch::new(epoch(entry.term)?), CommitSeq::new(lsn));
    let digest = config
        .stream()
        .link(prev.digest, stamp, CLUSTER_FRAME, bytes);
    Ok(LogCoord {
        term: entry.term,
        lsn,
        digest,
    })
}

pub(super) fn recover(
    media: &dyn Media,
    m: &mut Manifest,
    blobs: &BlobStore,
    donor: Option<&BlobStore>,
) -> Result<(WalTip, VecDeque<LogCoord>), Error> {
    let d = m.voter.as_deref().ok_or(Error::ForeignCommit)?;
    let mut objects = std::collections::BTreeSet::from_iter(d.image);
    // While intent is live scan_log reads only through the matched boundary.
    // Segments after it may already have disappeared in any order.
    let mut scan = scan_log(media, m)?;
    let mut coords = VecDeque::with_capacity(scan.records.len());
    let mut last = d.snapshot_boundary;
    let mut committed = last;
    let mut floor = d.snapshot_floor;
    let mut committed_floor = floor;
    for record in &scan.records {
        let entry = decode(record.payload())?;
        objects.extend(
            entry
                .dependencies
                .as_chunks::<32>()
                .0
                .iter()
                .map(|id| BlobId::from_bytes(*id)),
        );
        let next_floor = entry.floor;
        if next_floor < floor {
            return Err(Error::ArchiveDiverged);
        }
        floor = next_floor;
        last = coordinate(d.config, last, record.payload(), entry)?;
        if last.lsn != record.lsn().get() || last.term != u64::from(record.stamp().epoch().get()) {
            return Err(Error::ArchiveDiverged);
        }
        if last.lsn == d.committed.lsn {
            committed = last;
            committed_floor = floor;
        }
        coords.push_back(last);
    }
    if committed_floor != d.authority_floor
        || committed != d.committed
        || last.lsn != scan.last_lsn
        || d.pending_trim.is_some_and(|p| p != last)
    {
        return Err(Error::ArchiveDiverged);
    }
    // Repair never rewrites a log entry. Validate the complete local
    // history before asking the donor for any content, and reserve this
    // open's lease generation before issuing the first blob writer.
    let mut reserved = false;
    for id in objects {
        if let Err(error) = blobs.verify_object(id) {
            let Some(source) = donor else {
                return Err(error);
            };
            if !matches!(
                error,
                Error::BlobMissing { .. }
                    | Error::ChunkCorrupt { .. }
                    | Error::Corrupt { .. }
                    | Error::ArchiveDiverged
                    | Error::NotFound { .. }
            ) {
                return Err(error);
            }
            if !reserved {
                media.atomic_replace(crate::manifest::MANIFEST_NAME, &m.encode()?)?;
                reserved = true;
            }
            blobs.restore_object(id, source)?;
        }
    }
    let (tip, _) = reserve_wal(media, m, &mut scan)?;
    Ok((tip, coords))
}

fn pins(blobs: &BlobStore, bytes: &[u8]) -> Result<crate::PinnedBlobs, Error> {
    let mut charges = crate::BlobCharges::new();
    for raw in decode(bytes)?.dependencies.as_chunks::<32>().0 {
        let id = BlobId::from_bytes(*raw);
        charges.insert(id, blobs.reader(id)?.len());
    }
    blobs.pin_charges(&charges)
}

impl ClusterStore {
    pub fn committed_entry(&self, lsn: u64) -> Result<CommittedEntry, Error> {
        self.health.check()?;
        if lsn > self.durable.committed.lsn {
            return Err(Error::OutsideCoverage);
        }
        let bytes = self.frame(lsn)?;
        let entry = decode(&bytes)?;
        Ok(CommittedEntry {
            point: self.coord(lsn)?,
            barrier: entry.barrier,
            floor: entry.floor,
            attachments: entry
                .dependencies
                .as_chunks::<32>()
                .0
                .iter()
                .map(|id| BlobId::from_bytes(*id))
                .collect(),
            payload: entry.payload.to_vec(),
        })
    }
    pub(super) fn restore_hold(&self) -> Result<(), Error> {
        if let Some(ack) = self.durable.archived {
            if self.coord(ack.lsn)? != ack {
                return Err(Error::ArchiveDiverged);
            }
            self.storage.wal.resume_hold(self.durable.archive_cap)?;
            for lsn in ack.lsn.saturating_add(1)..=self.last().lsn {
                let bytes = self.frame(lsn)?;
                self.storage
                    .wal
                    .restore_charges(lsn, pins(&self.storage.blobs, &bytes)?)?;
            }
        }
        Ok(())
    }
    pub(super) fn frame(&self, lsn: u64) -> Result<Vec<u8>, Error> {
        let bytes = self.wire_frame(lsn)?;
        let term = epoch(self.coord(lsn)?.term)?;
        Ok(strict_kind(&bytes, lsn, term, term, CLUSTER_FRAME)?
            .payload
            .to_vec())
    }
    pub(super) fn wire_frame(&self, lsn: u64) -> Result<Vec<u8>, Error> {
        let prev = self.coord(lsn.checked_sub(1).ok_or(Error::OutsideCoverage)?)?;
        let point = self.coord(lsn)?;
        let loan = self.storage.wal.loan(prev.lsn, lsn)?;
        let name = loan.segments.first().ok_or(Error::OutsideCoverage)?.name();
        let len = loan
            .ends
            .first()
            .and_then(|e| e.checked_sub(loan.starts_at))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(Error::OutsideCoverage)?;
        let bytes = self.storage.media.read_range(&name, loan.starts_at, len)?;
        let term = epoch(point.term)?;
        let frame = strict_kind(&bytes, lsn, term, term, CLUSTER_FRAME)?;
        if coordinate(
            self.durable.config,
            prev,
            frame.payload,
            decode(frame.payload)?,
        )? != point
        {
            return Err(Error::ArchiveDiverged);
        }
        Ok(bytes)
    }
    pub(super) fn store_entry(&mut self, prev: LogCoord, bytes: &[u8]) -> Result<LogCoord, Error> {
        let point = extend(self.durable.config, prev, bytes, &self.storage.blobs)?;
        if point.term > self.durable.term {
            return Err(Error::ForeignCommit);
        }
        let record = RecordPayload::clustered(bytes, epoch(point.term)?)?;
        if point.lsn <= self.last().lsn {
            if self.coord(point.lsn)? == point {
                if self.frame(point.lsn)? != bytes {
                    return Err(Error::ArchiveDiverged);
                }
                return Ok(point);
            }
            if prev.lsn < self.durable.committed.lsn
                || prev.lsn < self.durable.snapshot_boundary.lsn
            {
                return Err(refused("cannot replace committed history"));
            }
            let mut next = self.manifest()?;
            next.voter
                .as_deref_mut()
                .ok_or(Error::ForeignCommit)?
                .pending_trim = Some(prev);
            next.durable_through = prev.lsn;
            self.reload(next)?;
        }
        if self.last() != prev {
            return Err(Error::OutsideCoverage);
        }
        let holds = if self.durable.archived.is_some() {
            vec![pins(&self.storage.blobs, bytes)?]
        } else {
            Vec::new()
        };
        let lsn = self.storage.wal.append(
            &[record],
            Some(Need::Durable),
            holds,
            decode(bytes)?.barrier,
        )?;
        if lsn != point.lsn || self.storage.wal.synced_through() != lsn {
            return self.checked(Err(Error::ForeignCommit));
        }
        self.coords.push_back(point);
        self.storage.blobs.adopted(
            decode(bytes)?
                .dependencies
                .as_chunks::<32>()
                .0
                .iter()
                .map(|id| BlobId::from_bytes(*id)),
        )?;
        // A match promises readable, exact bytes, including the object closure.
        self.checked(self.frame(point.lsn))?;
        self.persist()?;
        Ok(point)
    }
}
