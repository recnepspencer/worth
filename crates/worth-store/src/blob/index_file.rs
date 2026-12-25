//! Persisting the index: one `WRSTSIX1` file per segment, and recovery
//! from those files and the segments' tails.
//!
//! A segment's index file (`<id>.idx`, one `atomic_replace`) names every
//! chunk and object frame of the segment the index still holds, and the
//! segment length it covers. It is written only for segments whose entries
//! changed — during a checkpoint or collection pass (after syncing every
//! unsynced segment), or after `sync_segments` for sealed segments whose
//! prefix is completely durable and that have not lost entries — so an index
//! file never names a frame a power loss could drop and never drops an entry
//! whose replacement is not yet durable. On open each
//! segment loads its index file, then scans the frames past the covered
//! length: they were appended since, and are indexed in order, a later
//! frame of a chunk or blob replacing an earlier one. A torn tail of the
//! newest segment is cut off, and a tail found is synced, since after a
//! process crash it may sit only in the page cache; so is any unscanned
//! garbage past the covered length of a sealed segment, so a later index
//! file never covers bytes a power loss could still take. A frame naming a
//! chunk or blob an earlier segment's index file names leaves that file
//! stale, so its segment is marked for rewriting. An object frame found by
//! a scan counts (and commits its lease) only once every chunk it names is
//! indexed: a commit spanning a segment roll can see its newer segment
//! synced by another writer while its older one's tail is lost. A missing
//! or damaged index file only costs a longer scan; what it records beyond
//! the scan is collection and quarantine, so at worst garbage returns for
//! the next pass.

use std::collections::{BTreeMap, BTreeSet};

use crate::blob::frame::{FrameScanner, Scanned};
use crate::blob::index::{BlobIndex, ObjectEntry};
use crate::blob::recover::BlobRepair;
use crate::blob::segment::{index_name, parse_file, segment_name, Frame, Location, SEGMENTS_DIR};
use crate::blob::{BlobId, ChunkId, LeaseId};
use crate::little_endian::{LeReader, LeWriter};
use crate::media::read_all;
use crate::{Error, Media};

const MAGIC: &[u8; 8] = b"WRSTSIX1";

/// The entries one index file records.
#[derive(Default)]
struct SegmentEntries {
    chunks: Vec<(ChunkId, Location)>,
    objects: Vec<(BlobId, ObjectEntry)>,
}

fn encode(segment: u64, covered: u64, entries: &SegmentEntries) -> Result<Vec<u8>, Error> {
    let mut writer =
        LeWriter::with_capacity(32 + 48 * entries.chunks.len() + 56 * entries.objects.len());
    writer.bytes(MAGIC).u64(segment).u64(covered);
    writer.count(entries.chunks.len())?;
    for (id, at) in &entries.chunks {
        writer.bytes(id).u64(at.offset).u64(at.len);
    }
    writer.count(entries.objects.len())?;
    for (blob, entry) in &entries.objects {
        writer
            .bytes(&blob.to_bytes())
            .u64(entry.at.offset)
            .u64(entry.at.len)
            .u64(entry.lease.get());
    }
    Ok(writer.finish_with_crc())
}

fn decode(segment: u64, bytes: &[u8]) -> Result<(u64, SegmentEntries), Error> {
    let name = index_name(segment);
    let mut reader = LeReader::checked(&name, bytes)?;
    reader.expect(MAGIC, "not a WRSTSIX1 segment index")?;
    if reader.u64()? != segment {
        return Err(Error::corrupt(&name, 8, "indexes another segment"));
    }
    let covered = reader.u64()?;
    let at = |reader: &mut LeReader<'_>| -> Result<Location, Error> {
        Ok(Location {
            segment,
            offset: reader.u64()?,
            len: reader.u64()?,
        })
    };
    let mut entries = SegmentEntries::default();
    for _ in 0..reader.count(48)? {
        entries.chunks.push((reader.array()?, at(&mut reader)?));
    }
    for _ in 0..reader.count(56)? {
        let blob = BlobId::from_bytes(reader.array()?);
        let at = at(&mut reader)?;
        let lease = LeaseId::new(reader.u64()?);
        entries.objects.push((blob, ObjectEntry { at, lease }));
    }
    reader.end()?;
    Ok((covered, entries))
}

/// Syncs every unsynced segment and then writes the index file of every
/// segment whose entries changed. Syncing all segments first ensures an
/// older segment's rewritten index never drops an entry whose replacement
/// in a newer segment is not yet power-loss durable. Called under the
/// blob state lock.
pub(crate) fn persist(index: &mut BlobIndex, media: &dyn Media) -> Result<(), Error> {
    let dirty: BTreeSet<u64> = index
        .segments()
        .filter(|(_, state)| state.dirty)
        .map(|(id, _)| id)
        .collect();
    if dirty.is_empty() {
        return Ok(());
    }
    let unsynced: Vec<u64> = index
        .segments()
        .filter(|(_, state)| state.durable < state.len)
        .map(|(id, _)| id)
        .collect();
    for segment in unsynced {
        index.sync(media, segment)?;
    }
    persist_selected(index, media, dirty)
}

/// Persists `.idx` for every dirty sealed segment `s` that has not lost any
/// entries and for which every segment `<= s` is already power-loss durable
/// (`durable >= len`). Called under the blob state lock after `sync_segments`
/// so no `.idx` ever names an unindexed frame, vouches for an unsynced
/// earlier segment's chunks, or drops an entry superseded in an unsynced tail.
pub(crate) fn persist_durable_sealed(
    index: &mut BlobIndex,
    media: &dyn Media,
) -> Result<(), Error> {
    let mut eligible = BTreeSet::new();
    for (id, state) in index.segments() {
        if state.durable < state.len {
            break;
        }
        if state.dirty && !index.is_active(id) && !state.lost_entries {
            eligible.insert(id);
        }
    }
    persist_selected(index, media, eligible)
}

fn persist_selected(
    index: &mut BlobIndex,
    media: &dyn Media,
    dirty: BTreeSet<u64>,
) -> Result<(), Error> {
    if dirty.is_empty() {
        return Ok(());
    }
    let mut buckets: BTreeMap<u64, SegmentEntries> = dirty
        .iter()
        .map(|id| (*id, SegmentEntries::default()))
        .collect();
    for (id, at) in index.chunks() {
        if let Some(bucket) = buckets.get_mut(&at.segment) {
            bucket.chunks.push((id, at));
        }
    }
    for (blob, entry) in index.objects() {
        if let Some(bucket) = buckets.get_mut(&entry.at.segment) {
            bucket.objects.push((blob, entry));
        }
    }
    for (segment, entries) in buckets {
        let Some(state) = index.segment(segment) else {
            continue;
        };
        media.atomic_replace(&index_name(segment), &encode(segment, state.len, &entries)?)?;
        index.persisted(segment);
    }
    Ok(())
}

/// An object entry recovery found, resolved once every segment is read.
struct FoundObject {
    blob: BlobId,
    entry: ObjectEntry,
    /// The chunks a tail-scanned frame names; `None` for an entry an index
    /// file names (written only after its commit was durable).
    scanned: Option<Vec<ChunkId>>,
}

/// What recovering one segment found.
struct Recovered {
    len: u64,
    /// Frames past what its index file covered were found.
    tail: bool,
    /// Its header or index file was whole: appends may continue in it.
    valid: bool,
}

/// Loads every segment's index file and scans its tail. Answers the index
/// and every lease an object frame says committed.
pub(crate) fn load(
    media: &dyn Media,
    roll_bytes: u64,
    repairs: &mut Vec<BlobRepair>,
) -> Result<(BlobIndex, BTreeSet<LeaseId>), Error> {
    let mut segments = BTreeSet::new();
    let mut indexed = BTreeSet::new();
    for file in media.list(SEGMENTS_DIR)? {
        match parse_file(&file) {
            Some((segment, true)) => segments.insert(segment),
            Some((segment, false)) => indexed.insert(segment),
            None => false,
        };
    }
    for orphan in indexed.difference(&segments) {
        repairs.push(BlobRepair::Remove(index_name(*orphan)));
    }
    let newest = segments.last().copied();
    let next = segments.iter().chain(&indexed).max().map_or(1, |id| id + 1);
    let mut index = BlobIndex::new(roll_bytes, next);
    let mut objects = Vec::new();
    for &segment in &segments {
        let is_newest = Some(segment) == newest;
        let found = recover(media, &mut index, &mut objects, segment, is_newest, repairs)?;
        index.adopt(segment, found.len, found.tail, is_newest && found.valid);
        // A process can exit inside roll after the rename: the adopted tip
        // may serve new appends without another directory flush, even when
        // recovery found just its header. Its index is written only after
        // roll's durable replace returned, so a tip its index covers
        // witnesses that flush and needs none.
        if is_newest && !(found.valid && !found.tail) {
            repairs.push(BlobRepair::SyncNamespace(SEGMENTS_DIR));
        }
    }
    let mut committed = BTreeSet::new();
    for object in objects {
        let chunks = object.scanned.as_deref().unwrap_or_default();
        if chunks.iter().all(|id| index.chunk(id).is_some()) {
            committed.insert(object.entry.lease);
            index.resolve_object(object.blob, object.entry);
        }
    }
    index.recount();
    Ok((index, committed))
}

fn recover(
    media: &dyn Media,
    index: &mut BlobIndex,
    objects: &mut Vec<FoundObject>,
    segment: u64,
    is_newest: bool,
    repairs: &mut Vec<BlobRepair>,
) -> Result<Recovered, Error> {
    let name = segment_name(segment);
    let len = media.stat(&name)?.unwrap_or(0);
    let stored = match read_all(media, &index_name(segment)) {
        Ok(bytes) => decode(segment, &bytes)
            .ok()
            .filter(|(covered, _)| *covered <= len),
        Err(Error::NotFound { .. }) => None,
        Err(error) => return Err(error),
    };
    let mut at = 0;
    if let Some((covered, entries)) = stored {
        // Inserting marks a superseded earlier segment for rewriting.
        for (id, location) in entries.chunks {
            index.insert_chunk(id, location);
        }
        objects.extend(
            entries
                .objects
                .into_iter()
                .map(|(blob, entry)| FoundObject {
                    blob,
                    entry,
                    scanned: None,
                }),
        );
        at = covered;
    }
    let scanned_from = at;
    let mut scanner = FrameScanner::new(media, &name, len);
    loop {
        match scanner.next_at(at)? {
            Scanned::Whole { kind, body, end } => {
                let location = Location {
                    segment,
                    offset: at,
                    len: end - at,
                };
                match Frame::parse(kind, &body) {
                    Some(Frame::Header(id)) if at == 0 && id == segment => {}
                    Some(Frame::Chunk { id, .. }) if at > 0 => {
                        index.insert_chunk(id, location);
                    }
                    Some(Frame::Object {
                        blob,
                        lease,
                        record,
                    }) if at > 0 => objects.push(FoundObject {
                        blob,
                        entry: ObjectEntry {
                            at: location,
                            lease,
                        },
                        scanned: Some(record.chunks),
                    }),
                    _ => break,
                }
                at = end;
            }
            // Bit rot inside the file: skip the frame, keep what follows.
            Scanned::Damaged { end } if end < len && at > 0 => at = end,
            Scanned::Damaged { .. } | Scanned::Short => break,
        }
    }
    let valid = at > 0;
    let mut len = len;
    if is_newest && valid && at < len {
        repairs.push(BlobRepair::Truncate(name.clone(), at));
        len = at;
    }
    if len > scanned_from {
        repairs.push(BlobRepair::SyncSegment(name));
    }
    Ok(Recovered {
        len,
        tail: at > scanned_from,
        valid,
    })
}
