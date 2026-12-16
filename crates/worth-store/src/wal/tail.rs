//! Frames committed but not yet handed to the media.

use std::collections::VecDeque;

use worth_id::usize_to_u64;

use crate::wal::frame::{ChunkedRecord, ValidatedRecord};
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
///
/// A record longer than one frame is not encoded here: its owned payload
/// waits as a [`ChunkedRecord`] and a leader streams its frames in a round
/// of its own, so the tail never holds a second copy of it.
#[derive(Default)]
pub(super) struct UnflushedWalTail {
    bytes: Vec<u8>,
    /// `(lsn, end offset in bytes)` of each buffered frame, ascending.
    frames: VecDeque<(u64, usize)>,
    /// The chunked records, ascending; their LSNs interleave with `frames`.
    chunked: VecDeque<ChunkedRecord>,
    /// The wire bytes the chunked records will occupy.
    chunked_bytes: usize,
    /// The buffers of the last batch written, kept for the next one.
    spare: TailBatch,
}

/// A prefix of the tail taken by a leader.
#[derive(Default)]
pub(crate) struct TailBatch {
    pub(crate) bytes: Vec<u8>,
    /// `(lsn, wire length)` of each record, ascending.
    pub(crate) frames: Vec<(u64, usize)>,
    /// The batch's one record when it is chunked: `frames` then names only
    /// it and `bytes` is empty.
    pub(crate) chunked: Option<ChunkedRecord>,
}

impl TailBatch {
    pub(crate) fn last_lsn(&self) -> Option<u64> {
        self.frames.last().map(|(lsn, _)| *lsn)
    }

    /// The encoded bytes of a run of whole frames. The frame lengths sum to
    /// the batch's bytes, so a run outside them is an internal fault the
    /// leader refuses (fusing the store) rather than writes short.
    pub(crate) fn run(&self, run: std::ops::Range<usize>) -> Result<&[u8], Error> {
        let start = usize_to_u64(run.start);
        self.bytes
            .get(run)
            .ok_or_else(|| Error::corrupt("wal tail", start, "frame run outside the batch"))
    }
}

impl UnflushedWalTail {
    /// Stamps `record` with `lsn` and `epoch` at the end of the tail.
    pub(crate) fn push(&mut self, lsn: u64, epoch: u32, record: ValidatedRecord<'_>) {
        match record.stamp(lsn, epoch, &mut self.bytes) {
            None => self.frames.push_back((lsn, self.bytes.len())),
            Some(chunked) => {
                self.chunked_bytes = self.chunked_bytes.saturating_add(chunked.wire_len());
                self.chunked.push_back(chunked);
            }
        }
    }

    pub(super) fn len_bytes(&self) -> usize {
        self.bytes.len().saturating_add(self.chunked_bytes)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.frames.is_empty() && self.chunked.is_empty()
    }

    /// Takes the longest prefix within `max_frames` and `max_bytes`, but
    /// always at least one record when any is buffered. A chunked record
    /// is always taken alone.
    pub(crate) fn take(&mut self, max_frames: usize, max_bytes: usize) -> TailBatch {
        let next_chunked = self.chunked.front().map(ChunkedRecord::lsn);
        let chunked_first = next_chunked
            .is_some_and(|lsn| self.frames.front().is_none_or(|&(first, _)| lsn < first));
        if chunked_first && let Some(record) = self.chunked.pop_front() {
            self.chunked_bytes = self.chunked_bytes.saturating_sub(record.wire_len());
            let mut batch = std::mem::take(&mut self.spare);
            batch.bytes.clear();
            batch.frames.clear();
            batch.frames.push((record.lsn(), record.wire_len()));
            batch.chunked = Some(record);
            return batch;
        }
        let mut count = 0;
        let mut end = 0;
        for &(lsn, frame_end) in &self.frames {
            if next_chunked.is_some_and(|chunked| lsn > chunked)
                || (count > 0 && (count >= max_frames || frame_end > max_bytes))
            {
                break;
            }
            count += 1;
            end = frame_end;
        }
        let TailBatch {
            bytes: mut rest,
            mut frames,
            ..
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
        TailBatch {
            bytes,
            frames,
            chunked: None,
        }
    }

    /// Keeps a written batch's buffers for the next one, holding on to at
    /// most `max_bytes` of capacity.
    pub(super) fn recycle(&mut self, mut batch: TailBatch, max_bytes: usize) {
        batch.chunked = None;
        batch.bytes.clear();
        batch.bytes.shrink_to(max_bytes);
        self.spare = batch;
    }
}
