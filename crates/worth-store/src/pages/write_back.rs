//! Write-back: dirty frames into their slots, a run of adjacent slots per write.

use worth_id::usize_to_u64;

use crate::pages::node_store::{encode_slot, slot_offset, PagesInner, PagesState};
use crate::pages::{PAGE_SLOT_BYTES, SLOTS_NAME};
use crate::Error;

/// The most bytes one write of adjacent slots carries.
const RUN_BYTES: usize = 1 << 20;

/// Adjacent dirty slots gathered for one write.
#[derive(Default)]
struct Run {
    first: u64,
    bytes: Vec<u8>,
    /// Each slot in the run, its generation and its payload's length.
    pages: Vec<(u64, u64, u64)>,
}

impl Run {
    /// Whether `slot` extends the run without making it outgrow one write.
    fn extends(&self, slot: u64) -> bool {
        self.pages.is_empty()
            || (slot == self.first + usize_to_u64(self.pages.len())
                && self.pages.len() * PAGE_SLOT_BYTES < RUN_BYTES)
    }

    /// Adds a slot, zero-filling the tail of the one before it: a slot is
    /// read only up to the length its header records.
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
    /// waiting to be retired, one write per run of adjacent slots. A written
    /// frame counts as on the media and leaves the dirty set; the slots
    /// file syncs once, before the next index names any of them (see
    /// `write_index`), however many write-backs fed that index. A failed
    /// write leaves its run and every later frame dirty, and fuses the
    /// media, so nothing written since the last sync can count durable.
    pub(super) fn write_back(&self, state: &mut PagesState) -> Result<(), Error> {
        let mut run = Run::default();
        for (slot, generation, bytes) in self.pool.dirty_frames(self.home) {
            let current = state.table.live_mut(slot).map(|live| live.generation);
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
            if let Some(live) = state.table.live_mut(slot) {
                live.on_media = true;
            }
            self.pool.mark_clean(self.key(slot), generation);
            state.dirty_bytes -= len;
        }
        Ok(())
    }
}
