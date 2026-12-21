//! Write-back and slot wire codec: dirty frames into adjacent runs in `slots.dat`.

use std::sync::Arc;

use worth_id::{u32_to_usize, usize_to_u64};

use crate::crc32c::checksum;
use crate::little_endian::LeReader;
use crate::pages::node_store::{slot_offset, PagesInner, PagesState};
use crate::pages::{MAX_PAGE_BYTES, PAGE_HEADER_BYTES, PAGE_SLOT_BYTES, SLOTS_NAME};
use crate::{Error, Media, PageRef};

/// The most bytes one write of adjacent slots carries.
const RUN_BYTES: usize = 1 << 20;

pub(super) fn page_len(payload: &[u8]) -> Result<u32, Error> {
    let too_large = || Error::TooLarge {
        bytes: usize_to_u64(payload.len()),
        limit: usize_to_u64(MAX_PAGE_BYTES),
    };
    if payload.len() > MAX_PAGE_BYTES {
        return Err(too_large());
    }
    u32::try_from(payload.len()).map_err(|_| too_large())
}

pub(super) fn encode_slot(generation: u64, payload: &[u8]) -> Result<Vec<u8>, Error> {
    let len = page_len(payload)?;
    let mut slot = Vec::with_capacity(PAGE_HEADER_BYTES + payload.len());
    slot.extend_from_slice(&generation.to_le_bytes());
    slot.extend_from_slice(&len.to_le_bytes());
    let crc = checksum(&[&slot, payload]);
    slot.extend_from_slice(&crc.to_le_bytes());
    slot.extend_from_slice(payload);
    Ok(slot)
}

pub(super) fn decode_slot(raw: &[u8], page: PageRef, offset: u64) -> Result<Arc<[u8]>, Error> {
    let mut reader = LeReader::new(SLOTS_NAME, raw);
    let generation = reader.u64()?;
    let len = reader.u32()?;
    let crc = reader.u32()?;
    if generation != page.generation() {
        return Err(Error::StaleGeneration {
            slot: page.slot(),
            presented: page.generation(),
            current: generation,
        });
    }
    let payload = reader.take(u32_to_usize(len))?;
    reader.end()?;
    if checksum(&[&generation.to_le_bytes(), &len.to_le_bytes(), payload]) != crc {
        return Err(Error::corrupt(SLOTS_NAME, offset, "page checksum mismatch"));
    }
    Ok(Arc::from(payload))
}

#[derive(Default)]
struct Run {
    first: u64,
    bytes: Vec<u8>,
    pages: Vec<(u64, u64, u64)>,
}

impl Run {
    fn extends(&self, slot: u64) -> bool {
        self.pages.is_empty()
            || (slot == self.first + usize_to_u64(self.pages.len())
                && self.pages.len() * PAGE_SLOT_BYTES < RUN_BYTES)
    }

    fn push(&mut self, slot: u64, generation: u64, payload: &[u8]) -> Result<(), Error> {
        if self.pages.is_empty() {
            self.first = slot;
        } else {
            self.bytes.resize(self.pages.len() * PAGE_SLOT_BYTES, 0);
        }
        self.bytes
            .extend_from_slice(&encode_slot(generation, payload)?);
        self.pages
            .push((slot, generation, usize_to_u64(payload.len())));
        Ok(())
    }
}

impl PagesInner {
    /// Writes every dirty frame of this home into its slot, except pages
    /// waiting to be retired, one write per run of adjacent slots.
    pub(super) fn write_back(&self, state: &mut PagesState) -> Result<(), Error> {
        let mut run = Run::default();
        for (slot, generation, bytes) in self.pool.dirty_frames(self.home) {
            let current = state
                .table
                .overlay_live_mut(slot)
                .map(|live| live.generation);
            if state.retiring.contains(&slot) || current != Some(generation) {
                continue;
            }
            if !run.extends(slot) {
                self.write_run(state, std::mem::take(&mut run))?;
            }
            run.push(slot, generation, &bytes)?;
        }
        self.write_run(state, run)
    }

    fn write_run(&self, state: &mut PagesState, run: Run) -> Result<(), Error> {
        if run.pages.is_empty() {
            return Ok(());
        }
        self.media
            .write_at(SLOTS_NAME, slot_offset(run.first), &run.bytes)?;
        state.unsynced = true;
        for (slot, generation, len) in run.pages {
            if let Some(live) = state.table.overlay_live_mut(slot) {
                live.on_media = true;
            }
            self.pool.mark_clean(self.key(slot), generation);
            state.dirty_bytes -= len;
        }
        Ok(())
    }
}
