//! Frames a checkpoint collapse left unpublished.
//!
//! Checkpoint publishes only the last root of a committed chain, so a frame
//! that only intermediate committed roots read is never written. A reader
//! that captured one of those roots before the collapse still reads such a
//! frame from residency, so the frame stays resident until no reader
//! registration reaches the intermediate roots. No new reader can capture
//! one: the committed root was already the published root when the chain was
//! taken.

use super::PhysicalCurrentRootOwner;
use crate::physical_runtime::record_serving::StagedCandidateFrame;

/// Resident frames read only by committed roots `first..=last`.
pub(in crate::physical_runtime) struct SupersededCommittedFrames {
    first: u64,
    last: u64,
    frames: Vec<StagedCandidateFrame>,
}

impl SupersededCommittedFrames {
    /// `None` when there is nothing to hold: no frame, or no intermediate
    /// root between `durable` and `published`.
    pub(in crate::physical_runtime) fn between(
        durable: u64,
        published: u64,
        frames: Vec<StagedCandidateFrame>,
    ) -> Option<Self> {
        let first = durable.checked_add(1)?;
        let last = published.checked_sub(1)?;
        if frames.is_empty() || first > last {
            discard(frames);
            return None;
        }
        Some(Self {
            first,
            last,
            frames,
        })
    }
}

impl PhysicalCurrentRootOwner {
    /// Committed root generations in `first..=last` a durable pin names. A
    /// pinned root must survive restart, so checkpoint writes it as well as
    /// the published root. `None` while pins are not yet restored: then every
    /// intermediate root counts as pinned. No new pin can name one of them:
    /// pins capture the committed root, which is already past `last`.
    pub(in crate::physical_runtime) fn pinned_roots_between(
        &self,
        first: u64,
        last: u64,
    ) -> Option<std::collections::BTreeSet<u64>> {
        let pins = self.read_protection.pins();
        if !pins.restored() {
            return None;
        }
        Some(
            pins.live_pin_ids()
                .into_iter()
                .filter_map(|pin| pins.root(pin))
                .filter(|generation| (first..=last).contains(generation))
                .collect(),
        )
    }

    /// Holds `parked`, then releases every held set no live reader
    /// registration reaches. A durable pin needs none of these frames:
    /// checkpoint writes every pinned root. Called by every checkpoint
    /// publication, so a set outlives its last reader by at most one
    /// checkpoint; close releases the rest once read protection is closed.
    pub(in crate::physical_runtime) fn release_superseded_frames(
        &self,
        parked: Option<SupersededCommittedFrames>,
    ) {
        let released = {
            let mut state = self.lock_publication_state();
            state.superseded.extend(parked);
            let (released, held) = std::mem::take(&mut state.superseded)
                .into_iter()
                .partition::<Vec<_>, _>(|set| {
                    !self
                        .read_protection
                        .registration_between(set.first, set.last)
                });
            state.superseded = held;
            released
        };
        for set in released {
            discard(set.frames);
        }
    }
}

fn discard(frames: Vec<StagedCandidateFrame>) {
    frames.into_iter().for_each(StagedCandidateFrame::discard);
}
