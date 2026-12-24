//! Pure in-memory spill overlay and zero-rehash coalesced flush.
//!
//! During transaction sealing, spilled fields and derived blobs are chunked
//! and SHA-256 hashed once into [`OverlayMem`] with zero `RamDisk`/`RamMedia`
//! framing. Flushing one or more overlays (plus any direct unflushed spills)
//! into the backing store appends all fresh chunks and object records in one
//! run and calls `sync_segments` once.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use worth_id::usize_to_u64;

use crate::blob::copy::held_matches;
use crate::blob::index::BlobIndex;
use crate::blob::object::ObjectRecord;
use crate::blob::segment::Location;
use crate::blob::store::BlobsState;
use crate::blob::writer::append_frames;
use crate::blob::{sha256, BlobId, BlobPin, BlobStore, ChunkId, LeaseId, CHUNK_BYTES};
use crate::Error;

/// One pre-hashed, verified blob held in an overlay's memory.
#[derive(Clone)]
pub(crate) struct OverlayObject {
    pub(crate) len: u64,
    pub(crate) chunks: Vec<(ChunkId, Arc<[u8]>)>,
}

/// Pure in-memory storage for an overlay [`BlobStore`].
#[derive(Default)]
pub(crate) struct OverlayMem {
    pub(crate) objects: BTreeMap<BlobId, OverlayObject>,
    pub(crate) chunks: BTreeMap<ChunkId, Arc<[u8]>>,
}

impl OverlayMem {
    pub(crate) fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    pub(crate) fn contains(&self, blob: &BlobId) -> bool {
        self.objects.contains_key(blob)
    }

    pub(crate) fn object(&self, blob: &BlobId) -> Option<ObjectRecord> {
        let obj = self.objects.get(blob)?;
        Some(ObjectRecord {
            len: obj.len,
            chunks: obj.chunks.iter().map(|(id, _)| *id).collect(),
        })
    }

    pub(crate) fn chunk(&self, chunk: &ChunkId) -> Option<Arc<[u8]>> {
        self.chunks.get(chunk).cloned()
    }

    pub(crate) fn read_all(&self, blob: &BlobId) -> Option<Vec<u8>> {
        let obj = self.objects.get(blob)?;
        let mut out = Vec::with_capacity(usize::try_from(obj.len).unwrap_or(0));
        for (_, bytes) in &obj.chunks {
            out.extend_from_slice(bytes);
        }
        Some(out)
    }

    pub(crate) fn insert_chunk(&mut self, id: ChunkId, bytes: Arc<[u8]>) -> Arc<[u8]> {
        self.chunks.entry(id).or_insert(bytes).clone()
    }

    pub(crate) fn insert_object(
        &mut self,
        id: BlobId,
        len: u64,
        chunks: Vec<(ChunkId, Arc<[u8]>)>,
    ) {
        self.objects.insert(id, OverlayObject { len, chunks });
    }
}

pub(super) fn overlay_flush(
    state: &mut BlobsState,
    lease: LeaseId,
    batch: &mut Vec<(ChunkId, Vec<u8>)>,
    durable: &mut usize,
) -> Result<bool, Error> {
    let Some(mem) = &mut state.overlay else {
        return Ok(false);
    };
    let open = state
        .leases
        .get_mut(&lease)
        .ok_or(Error::LeaseMissing { lease: lease.get() })?;
    for (id, bytes) in batch.drain(..) {
        mem.insert_chunk(id, Arc::<[u8]>::from(bytes));
        open.record.chunks.push(id);
    }
    *durable = open.record.chunks.len();
    Ok(true)
}

pub(super) fn overlay_seal(
    store: &BlobStore,
    state: &mut BlobsState,
    (lease, frame): (LeaseId, LeaseId),
    (blob, len): (BlobId, u64),
    batch: &mut Vec<(ChunkId, Vec<u8>)>,
    tail: &mut Vec<u8>,
) -> Result<Option<BlobPin>, Error> {
    let Some(mem) = &mut state.overlay else {
        return Ok(None);
    };
    let open = state
        .leases
        .get(&lease)
        .ok_or(Error::LeaseMissing { lease: lease.get() })?;
    let mut chunks = Vec::with_capacity(open.record.chunks.len() + batch.len() + 1);
    for id in &open.record.chunks {
        let data = mem.chunk(id).ok_or_else(|| Error::ChunkCorrupt {
            chunk: crate::blob::hex(id),
        })?;
        chunks.push((*id, data));
    }
    for (id, bytes) in batch.drain(..) {
        let data = mem.insert_chunk(id, Arc::<[u8]>::from(bytes));
        chunks.push((id, data));
    }
    let tail_bytes = std::mem::take(tail);
    if !tail_bytes.is_empty() {
        let id = sha256(&tail_bytes);
        let data = mem.insert_chunk(id, Arc::<[u8]>::from(tail_bytes));
        chunks.push((id, data));
    }
    mem.insert_object(blob, len, chunks);
    if frame == lease {
        state.leases.remove(&lease);
    }
    Ok(Some(store.pin(state, blob)))
}

impl BlobStore {
    /// Whether this overlay holds at least one staged blob in memory.
    pub fn has_overlay_blobs(&self) -> bool {
        self.inner
            .state_unchecked()
            .overlay
            .as_ref()
            .is_some_and(|mem| !mem.is_empty())
    }

    /// Flushes every blob held in `overlays` (zero re-hashing) plus any
    /// direct `(expected_id, bytes)` spills into `self` in one coalesced
    /// append run and one `sync_segments` pass, returning pins held until
    /// publication.
    pub fn flush_spills(
        &self,
        overlays: &[&BlobStore],
        extra: &[(BlobId, &[u8])],
    ) -> Result<Vec<BlobPin>, Error> {
        if self.inner.under.is_some() {
            return Err(Error::InvalidConfig {
                reason: "flush_spills targets the backing store, not an overlay",
            });
        }
        let mut objects: BTreeMap<BlobId, OverlayObject> = BTreeMap::new();
        for overlay in overlays {
            let state = overlay.inner.state()?;
            if let Some(mem) = &state.overlay {
                for (id, obj) in &mem.objects {
                    objects.entry(*id).or_insert_with(|| obj.clone());
                }
            }
        }
        let mut existing_pins = Vec::new();
        let mut existing_meta: Vec<(BlobId, Vec<ChunkId>)> = Vec::new();
        for &(expected, bytes) in extra {
            if objects.contains_key(&expected) {
                continue;
            }
            if let Ok(reader) = self.reader(expected)
                && reader.len() == usize_to_u64(bytes.len())
            {
                let (pin, chunks) = reader.into_pin_and_chunks();
                existing_pins.push(pin);
                existing_meta.push((expected, chunks));
                continue;
            }
            let obj = hash_once(expected, bytes)?;
            objects.insert(expected, obj);
        }
        if objects.is_empty() {
            if !existing_meta.is_empty() {
                let plan = {
                    let state = self.inner.state()?;
                    state
                        .index
                        .unsynced(existing_locations(&state.index, &existing_meta))
                };
                if !plan.is_empty() {
                    self.sync_segments(&plan)?;
                }
            }
            return Ok(existing_pins);
        }
        let mut pins = self.append_and_sync_objects(objects, &existing_meta)?;
        pins.extend(existing_pins);
        Ok(pins)
    }

    fn append_and_sync_objects(
        &self,
        objects: BTreeMap<BlobId, OverlayObject>,
        existing_meta: &[(BlobId, Vec<ChunkId>)],
    ) -> Result<Vec<BlobPin>, Error> {
        let staging = self.stage()?;
        let (placed, plan, pins) = {
            let mut state = self.inner.state()?;
            let mut queued: Vec<(BlobId, LeaseId, ObjectRecord)> =
                Vec::with_capacity(objects.len());
            let mut chunk_refs: Vec<(ChunkId, Arc<[u8]>)> = Vec::new();
            let mut seen_chunks = BTreeSet::new();
            for (blob, obj) in objects {
                let lease = state.issue_lease(self.inner.epoch)?;
                let mut ids = Vec::with_capacity(obj.chunks.len());
                for (cid, data) in obj.chunks {
                    ids.push(cid);
                    if seen_chunks.insert(cid) {
                        chunk_refs.push((cid, data));
                    }
                }
                queued.push((
                    blob,
                    lease,
                    ObjectRecord {
                        len: obj.len,
                        chunks: ids,
                    },
                ));
            }
            let BlobsState {
                leases,
                index,
                young,
                ..
            } = &mut *state;
            let open = leases
                .get_mut(&staging.lease())
                .ok_or(Error::LeaseMissing {
                    lease: staging.lease().get(),
                })?;
            let mut fresh = Vec::new();
            let mut stored = Vec::new();
            for (blob, lease, record) in &queued {
                match index.object(blob) {
                    Some(entry) => {
                        held_matches(self, *blob, entry.at, record)?;
                        stored.push(entry.at);
                    }
                    None => fresh.push((*blob, *lease, record)),
                }
            }
            let chunks: Vec<(ChunkId, &[u8])> = chunk_refs
                .iter()
                .map(|(id, data)| (*id, data.as_ref()))
                .collect();
            let mut plan = append_frames(index, self.inner.media.as_ref(), &chunks, &fresh)?;
            stored.extend(existing_locations(index, existing_meta));
            plan.extend(index.unsynced(stored));
            open.pending.extend(chunks.iter().map(|(id, _)| *id));
            let placed: Vec<(BlobId, LeaseId)> = fresh.iter().map(|(b, l, _)| (*b, *l)).collect();
            let mut ids = BTreeSet::new();
            for (blob, _, _) in &queued {
                young.insert(*blob);
                ids.insert(*blob);
            }
            let mut pins = Vec::with_capacity(ids.len());
            for blob in ids {
                pins.push(self.pin(&mut state, blob));
            }
            (placed, plan, pins)
        };
        let synced = self.sync_segments(&plan);
        let mut state = self.inner.state_unchecked();
        state.leases.remove(&staging.lease());
        if synced.is_err() {
            for (blob, lease) in &placed {
                if state.index.object(blob).map(|e| e.lease) == Some(*lease) {
                    state.index.remove_object(*blob);
                }
            }
        }
        drop(state);
        synced.map(|()| pins)
    }
}

fn existing_locations(index: &BlobIndex, existing: &[(BlobId, Vec<ChunkId>)]) -> Vec<Location> {
    let mut deps = Vec::new();
    for (blob, chunks) in existing {
        if let Some(entry) = index.object(blob) {
            deps.push(entry.at);
        }
        for chunk in chunks {
            if let Some(at) = index.chunk(chunk) {
                deps.push(at);
            }
        }
    }
    deps
}

fn hash_once(expected: BlobId, bytes: &[u8]) -> Result<OverlayObject, Error> {
    let mut whole = Sha256::new();
    let mut chunks = Vec::new();
    for slice in bytes.chunks(CHUNK_BYTES) {
        whole.update(slice);
        chunks.push((sha256(slice), Arc::<[u8]>::from(slice)));
    }
    if BlobId::from_bytes(whole.finalize().into()) != expected {
        return Err(Error::corrupt(
            &format!("blob {expected}"),
            0,
            "a spilled field differs from its reference",
        ));
    }
    Ok(OverlayObject {
        len: usize_to_u64(bytes.len()),
        chunks,
    })
}
