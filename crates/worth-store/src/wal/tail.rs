//! Frames committed but not yet handed to the media.

use std::collections::VecDeque;

use worth_id::usize_to_u64;

use crate::Error;

/// The encoded frames a group-commit leader has not written yet.
///
/// `MemoryOnly` commits stop here: they cost no write and no sync until a
/// stronger commit, a checkpoint, or the tail's own budget flushes them. A
/// leader drains a prefix; frames always reach the media in LSN order, so a
/// durable LSN implies every earlier LSN is durable too, across segments.
///
/// A leader hands its batch back with [`UnflushedWalTail::recycle`], so in
/// steady state frames are encoded into buffers that already have room and a
/// commit allocates nothing.
#[derive(Default)]
pub(crate) struct UnflushedWalTail {
    bytes: Vec<u8>,
    /// `(lsn, end offset in bytes)` of each buffered frame, ascending.
    frames: VecDeque<(u64, usize)>,
    /// The buffers of the last batch written, kept for the next one.
    spare: TailBatch,
}

/// A prefix of the tail taken by a leader.
#[derive(Default)]
pub(crate) struct TailBatch {
    pub(crate) bytes: Vec<u8>,
    /// `(lsn, frame length)` of each frame, ascending.
    pub(crate) frames: Vec<(u64, usize)>,
}

impl TailBatch {
    pub(crate) fn last_lsn(&self) -> Option<u64> {
        self.frames.last().map(|(lsn, _)| *lsn)
    }

    /// The encoded bytes of a run of whole frames. The frame lengths sum to
    /// the batch's bytes, so a run outside them is an internal fault the
    /// leader refuses (poisoning the log) rather than writes short.
    pub(crate) fn run(&self, run: std::ops::Range<usize>) -> Result<&[u8], Error> {
        let start = usize_to_u64(run.start);
        self.bytes
            .get(run)
            .ok_or_else(|| Error::corrupt("wal tail", start, "frame run outside the batch"))
    }
}

impl UnflushedWalTail {
    pub(crate) fn push(&mut self, lsn: u64, encode: impl FnOnce(&mut Vec<u8>)) {
        encode(&mut self.bytes);
        self.frames.push_back((lsn, self.bytes.len()));
    }

    pub(crate) fn len_bytes(&self) -> usize {
        self.bytes.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Takes the longest prefix within `max_frames` and `max_bytes`, but
    /// always at least one frame when any is buffered.
    pub(crate) fn take(&mut self, max_frames: usize, max_bytes: usize) -> TailBatch {
        let mut count = 0;
        let mut end = 0;
        for &(_, frame_end) in &self.frames {
            if count > 0 && (count >= max_frames || frame_end > max_bytes) {
                break;
            }
            count += 1;
            end = frame_end;
        }
        let TailBatch {
            bytes: mut rest,
            mut frames,
        } = std::mem::take(&mut self.spare);
        frames.clear();
        let mut start = 0;
        for (lsn, frame_end) in self.frames.drain(..count) {
            frames.push((lsn, frame_end - start));
            start = frame_end;
        }
        rest.clear();
        // `end` is a buffered frame's end offset, so it lies within `bytes`.
        rest.extend_from_slice(self.bytes.get(end..).unwrap_or_default());
        self.bytes.truncate(end);
        let bytes = std::mem::replace(&mut self.bytes, rest);
        for frame in &mut self.frames {
            frame.1 -= end;
        }
        TailBatch { bytes, frames }
    }

    /// Keeps a written batch's buffers for the next one, holding on to at
    /// most `max_bytes` of capacity.
    pub(crate) fn recycle(&mut self, mut batch: TailBatch, max_bytes: usize) {
        batch.bytes.clear();
        batch.bytes.shrink_to(max_bytes);
        self.spare = batch;
    }
}
