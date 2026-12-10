//! Persisting the index: one `WRSTSIX1` file per segment, and recovery
//! from those files and the segments' tails.
//!
//! A segment's index file (`<id>.idx`, one `atomic_replace`) names every
//! chunk and object frame of the segment the index still holds, and the
//! segment length it covers. It is written only for segments whose entries
//! changed (a checkpoint, a collection pass), after a full sync of the
//! segment, so it never names a frame a power loss could drop. On open each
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

use crate::blob::frame::{scan_at, Scanned};
use crate::blob::index::{BlobIndex, ObjectEntry};
use crate::blob::segment::{
    body_record, classify, index_name, parse_file, segment_name, Entry, Location, SEGMENTS_DIR,
};
use crate::blob::store::SyncPermit;
use crate::blob::{BlobId, ChunkId, LeaseId};
use crate::little_endian::{LeReader, LeWriter};
use crate::media::{read_all, sync_full};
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

/// Syncs and writes the index file of every segment whose entries
/// changed. Called under the blob state lock.
pub(crate) fn persist(
    index: &mut BlobIndex,
    media: &dyn Media,
    permit: &SyncPermit<'_>,
) -> Result<(), Error> {
    let dirty: BTreeSet<u64> = index
        .segments
        .iter()
        .filter(|(_, state)| state.dirty)
        .map(|(id, _)| *id)
        .collect();
    if dirty.is_empty() {
        return Ok(());
    }
    let mut buckets: BTreeMap<u64, SegmentEntries> = dirty
        .iter()
        .map(|id| (*id, SegmentEntries::default()))
        .collect();
    for (id, at) in &index.chunks {
        if let Some(bucket) = buckets.get_mut(&at.segment) {
            bucket.chunks.push((*id, *at));
        }
    }
    for (blob, entry) in &index.objects {
        if let Some(bucket) = buckets.get_mut(&entry.at.segment) {
            bucket.objects.push((*blob, *entry));
        }
    }
    for (segment, entries) in buckets {
        index.sync(media, segment, permit)?;
        let Some(state) = index.segments.get_mut(&segment) else {
            continue;
        };
        media.atomic_replace(&index_name(segment), &encode(segment, state.len, &entries)?)?;
        state.dirty = false;
    }
    Ok(())
}

/// An object frame a tail scan found, with the chunks its record names.
struct ScannedObject {
    blob: BlobId,
    entry: ObjectEntry,
    chunks: Vec<ChunkId>,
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
        media.remove(&index_name(*orphan))?;
    }
    let newest = segments.last().copied();
    let next = segments.iter().chain(&indexed).max().map_or(1, |id| id + 1);
    let mut index = BlobIndex::new(roll_bytes, next);
    let mut scanned = Vec::new();
    for &segment in &segments {
        let is_newest = Some(segment) == newest;
        let found = recover(media, &mut index, &mut scanned, segment, is_newest)?;
        index.adopt(segment, found.len, found.tail, is_newest && found.valid);
    }
    let mut committed = BTreeSet::new();
    for object in scanned {
        if object.chunks.iter().all(|id| index.chunks.contains_key(id)) {
            committed.insert(object.entry.lease);
        } else if index.objects.get(&object.blob).map(|e| e.at) == Some(object.entry.at) {
            index.remove_object(object.blob);
        }
    }
    index.recount();
    committed.extend(index.objects.values().map(|entry| entry.lease));
    Ok((index, committed))
}

fn recover(
    media: &dyn Media,
    index: &mut BlobIndex,
    scanned: &mut Vec<ScannedObject>,
    segment: u64,
    is_newest: bool,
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
        for (blob, entry) in entries.objects {
            index.insert_object(blob, entry);
        }
        at = covered;
    }
    let scanned_from = at;
    loop {
        match scan_at(media, &name, at, len)? {
            Scanned::Whole { kind, body, end } => {
                let location = Location {
                    segment,
                    offset: at,
                    len: end - at,
                };
                match classify(kind, &body) {
                    Some(Entry::Header(id)) if at == 0 && id == segment => {}
                    Some(Entry::Chunk(id)) if at > 0 => {
                        index.insert_chunk(id, location);
                    }
                    Some(Entry::Object(blob, lease)) if at > 0 => {
                        let Some(record) = body_record(&body) else {
                            break;
                        };
                        let entry = ObjectEntry {
                            at: location,
                            lease,
                        };
                        index.insert_object(blob, entry);
                        scanned.push(ScannedObject {
                            blob,
                            entry,
                            chunks: record.chunks,
                        });
                    }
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
        media.truncate(&name, at)?;
        len = at;
    }
    if len > scanned_from {
        sync_full(media, &name)?;
    }
    Ok(Recovered {
        len,
        tail: at > scanned_from,
        valid,
    })
}
