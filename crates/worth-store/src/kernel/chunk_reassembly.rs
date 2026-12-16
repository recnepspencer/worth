//! Chunked WAL records: the slice plan and the reassembly state machine.
//!
//! A record longer than one frame payload is cut into `4 MiB` slices and
//! written as `Begin, Cont*, End` frames under one `(lsn, epoch)`. The plan
//! proves the cut covers the payload exactly, every frame stays within the
//! frame ceiling and the wire length counts every header and prefix. The step
//! function admits only the canonical sequence of the store's own role: a
//! `Begin` opens, each `Cont` takes the next index of the same stamp, and only
//! an `End` that completes the exact declared length completes the record.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use super::wal_scan::{spec_frame_end, FRAME_HEADER_BYTES, MAX_FRAME_PAYLOAD};

verus_items! {
    /// The payload bytes of every chunk frame but the last.
    pub(crate) const WAL_CHUNK_SLICE_BYTES: u64 = 4 * 1024 * 1024;
    /// The longest logical record any decoder accepts, whatever the
    /// admission ceiling of the node that wrote it.
    pub(crate) const MAX_PROTOCOL_COMMIT_BYTES: u64 = 1024 * 1024 * 1024;
    /// `total_len: u64 || total_chunks: u32 || index: u32` ahead of slice 0.
    pub(crate) const BEGIN_PREFIX_BYTES: u64 = 16;
    /// `index: u32` ahead of a middle slice.
    pub(crate) const CONT_PREFIX_BYTES: u64 = 4;
    /// `index: u32 || sha256: [u8; 32]` ahead of the last slice.
    pub(crate) const END_PREFIX_BYTES: u64 = 36;

    /// What a frame kind means to a store of one role.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum FrameRole {
        Single,
        Begin,
        Cont,
        End,
    }

    /// How a record longer than one frame is cut.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct ChunkPlan {
        pub(crate) chunks: u32,
        pub(crate) last_slice: u64,
        /// Every frame header, prefix and slice of the record.
        pub(crate) wire_len: u64,
    }

    /// A chunk sequence opened by `Begin` and not yet ended.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct PendingChunks {
        pub(crate) lsn: u64,
        pub(crate) epoch: u32,
        pub(crate) total_len: u64,
        pub(crate) total_chunks: u32,
        pub(crate) next_index: u32,
        pub(crate) received: u64,
    }

    /// The fields of one checksummed chunk frame.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct ChunkFrame {
        pub(crate) role: FrameRole,
        pub(crate) lsn: u64,
        pub(crate) epoch: u32,
        pub(crate) index: u32,
        pub(crate) slice_len: u64,
        /// Declared by `Begin` only; zero elsewhere.
        pub(crate) total_len: u64,
        pub(crate) total_chunks: u32,
    }

    /// What one chunk frame does to the sequence.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum ChunkStep {
        /// The sequence is open (or still open): no record yet.
        Pending(PendingChunks),
        /// The last slice arrived: the record is whole.
        Complete,
        /// Not the canonical next frame: the valid prefix ends before it.
        Reject,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) open spec fn spec_role(kind: u8, clustered: bool) -> Option<FrameRole> {
        if !clustered {
            if kind == 1 { Some(FrameRole::Single) }
            else if kind == 3 { Some(FrameRole::Begin) }
            else if kind == 4 { Some(FrameRole::Cont) }
            else if kind == 5 { Some(FrameRole::End) }
            else { None }
        } else {
            if kind == 2 { Some(FrameRole::Single) }
            else if kind == 6 { Some(FrameRole::Begin) }
            else if kind == 7 { Some(FrameRole::Cont) }
            else if kind == 8 { Some(FrameRole::End) }
            else { None }
        }
    }

    pub(crate) open spec fn spec_chunks(len: int) -> int {
        (len - 1) / (WAL_CHUNK_SLICE_BYTES as int) + 1
    }

    /// The payload of frame `i` of a record of `len` bytes cut into `chunks`
    /// frames: its prefix and its slice.
    pub(crate) open spec fn spec_frame_payload(len: int, chunks: int, i: int) -> int {
        if i == 0 {
            (BEGIN_PREFIX_BYTES as int) + (WAL_CHUNK_SLICE_BYTES as int)
        } else if i == chunks - 1 {
            (END_PREFIX_BYTES as int) + len - (chunks - 1) * (WAL_CHUNK_SLICE_BYTES as int)
        } else {
            (CONT_PREFIX_BYTES as int) + (WAL_CHUNK_SLICE_BYTES as int)
        }
    }

    /// Where the scan's `frame_end` stands, from 0, after the first `n`
    /// frames of the record: the record's wire end once `n == chunks`.
    pub(crate) open spec fn spec_span(len: int, chunks: int, n: int) -> int
        decreases n,
    {
        if n <= 0 {
            0
        } else {
            spec_frame_end(spec_span(len, chunks, n - 1), spec_frame_payload(len, chunks, n - 1))
        }
    }

    /// Every frame but the last carries a whole slice and its prefix.
    proof fn lemma_span_prefix(len: int, chunks: int, n: int)
        requires
            1 <= n < chunks,
        ensures
            spec_span(len, chunks, n) == n * ((FRAME_HEADER_BYTES as int) + (WAL_CHUNK_SLICE_BYTES as int))
                + (BEGIN_PREFIX_BYTES as int) + (n - 1) * (CONT_PREFIX_BYTES as int),
        decreases n,
    {
        let before = spec_span(len, chunks, n - 1);
        assert(spec_span(len, chunks, n) == before + 24 + spec_frame_payload(len, chunks, n - 1));
        if n > 1 {
            lemma_span_prefix(len, chunks, n - 1);
            assert(spec_frame_payload(len, chunks, n - 1) == 4 + 4194304);
            assert(before + 24 + (4 + 4194304) == n * (24 + 4194304) + 16 + (n - 1) * 4)
                by (nonlinear_arith)
                requires before == (n - 1) * (24 + 4194304) + 16 + (n - 2) * 4;
        } else {
            assert(before == 0);
            assert(spec_frame_payload(len, chunks, 0) == 16 + 4194304);
        }
    }

    /// The scan's frame ends over a whole record sum to the closed form the
    /// writer computes.
    pub(crate) proof fn lemma_span_closed_form(len: int, chunks: int)
        requires
            2 <= chunks,
        ensures
            spec_span(len, chunks, chunks) == chunks * (FRAME_HEADER_BYTES as int)
                + (BEGIN_PREFIX_BYTES as int) + (chunks - 2) * (CONT_PREFIX_BYTES as int)
                + (END_PREFIX_BYTES as int) + len,
    {
        lemma_span_prefix(len, chunks, chunks - 1);
        let before = spec_span(len, chunks, chunks - 1);
        assert(spec_span(len, chunks, chunks) == before + 24 + spec_frame_payload(len, chunks, chunks - 1));
        assert(spec_frame_payload(len, chunks, chunks - 1) == 36 + len - (chunks - 1) * 4194304);
        assert(before + 24 + (36 + len - (chunks - 1) * 4194304)
            == chunks * 24 + 16 + (chunks - 2) * 4 + 36 + len) by (nonlinear_arith)
            requires before == (chunks - 1) * (24 + 4194304) + 16 + (chunks - 2) * 4;
    }

    pub(crate) open spec fn spec_chunked(len: int) -> bool {
        (MAX_FRAME_PAYLOAD as int) < len && len <= (MAX_PROTOCOL_COMMIT_BYTES as int)
    }
}

verus_fn! {
    /// The role a frame kind plays for a store of this role, or `None`
    /// when the kind belongs to the other role or to no role at all.
    pub(crate) fn frame_role(kind: u8, clustered: bool) -> (result: Option<FrameRole>);
    ensures { result == spec_role(kind, clustered), }
    body {
        let base = if clustered { 2u8 } else { 1u8 };
        let chunk = if clustered { 6u8 } else { 3u8 };
        if kind == base {
            Some(FrameRole::Single)
        } else if kind == chunk {
            Some(FrameRole::Begin)
        } else if kind == chunk + 1 {
            Some(FrameRole::Cont)
        } else if kind == chunk + 2 {
            Some(FrameRole::End)
        } else {
            None
        }
    }
}

verus_fn! {
    /// The cut of a record of `len` bytes, when it needs more than one frame
    /// and stays within the protocol ceiling.
    pub(crate) fn chunk_plan(len: u64) -> (result: Option<ChunkPlan>);
    ensures {
        match result {
            Some(plan) => spec_chunked(len as int)
                && plan.chunks as int == spec_chunks(len as int)
                && 2 <= plan.chunks
                && 1 <= plan.last_slice <= WAL_CHUNK_SLICE_BYTES
                && (plan.chunks as int - 1) * (WAL_CHUNK_SLICE_BYTES as int) + plan.last_slice as int == len as int
                && BEGIN_PREFIX_BYTES + WAL_CHUNK_SLICE_BYTES <= MAX_FRAME_PAYLOAD
                && END_PREFIX_BYTES + plan.last_slice <= MAX_FRAME_PAYLOAD
                && plan.wire_len as int == spec_span(len as int, plan.chunks as int, plan.chunks as int)
                && plan.wire_len as int > FRAME_HEADER_BYTES as int + len as int,
            None => !spec_chunked(len as int),
        },
    }
    body {
        if len <= 16 * 1024 * 1024 || len > MAX_PROTOCOL_COMMIT_BYTES {
            return None;
        }
        let whole = (len - 1) / WAL_CHUNK_SLICE_BYTES;
        verified! {
            assert(whole as int * 4194304 <= len as int - 1
                && len as int - 1 - whole as int * 4194304 < 4194304
                && 4 <= whole as int && whole as int <= 255) by (nonlinear_arith)
                requires
                    whole as int == (len as int - 1) / 4194304,
                    16777216 < len as int,
                    len as int <= 1073741824;
        }
        let last_slice = len - whole * WAL_CHUNK_SLICE_BYTES;
        let chunks = whole + 1;
        let wire_len = chunks * 24 + BEGIN_PREFIX_BYTES + (chunks - 2) * CONT_PREFIX_BYTES
            + END_PREFIX_BYTES + len;
        verified! {
            lemma_span_closed_form(len as int, chunks as int);
        }
        Some(ChunkPlan {
            // `whole <= 255`, so the count always fits.
            chunks: u32::try_from(chunks).unwrap_or(u32::MAX),
            last_slice,
            wire_len,
        })
    }
}

verus_fn! {
    /// Admits `frame` as the canonical successor of `pending` (or as the
    /// opening `Begin` when nothing is pending).
    pub(crate) fn chunk_step(pending: Option<PendingChunks>, frame: ChunkFrame) -> (result: ChunkStep);
    ensures {
        match result {
            ChunkStep::Pending(next) => next.lsn == frame.lsn
                && next.epoch == frame.epoch
                && frame.slice_len == WAL_CHUNK_SLICE_BYTES
                && next.received as int == next.next_index as int * (WAL_CHUNK_SLICE_BYTES as int)
                && next.next_index < next.total_chunks
                && match pending {
                    None => frame.role == FrameRole::Begin && frame.index == 0 && next.next_index == 1
                        && spec_chunked(next.total_len as int)
                        && next.total_chunks as int == spec_chunks(next.total_len as int),
                    Some(p) => frame.role == FrameRole::Cont
                        && p.lsn == frame.lsn && p.epoch == frame.epoch
                        && frame.index == p.next_index
                        && next.next_index as int == p.next_index as int + 1
                        && next.total_len == p.total_len && next.total_chunks == p.total_chunks,
                },
            ChunkStep::Complete => frame.role == FrameRole::End
                && match pending {
                    None => false,
                    Some(p) => p.lsn == frame.lsn && p.epoch == frame.epoch
                        && frame.index == p.next_index
                        && frame.index as int + 1 == p.total_chunks as int
                        && 1 <= frame.slice_len <= WAL_CHUNK_SLICE_BYTES
                        && p.received as int + frame.slice_len as int == p.total_len as int,
                },
            ChunkStep::Reject => true,
        },
    }
    body {
        match (pending, frame.role) {
            (None, FrameRole::Begin) => {
                let Some(plan) = chunk_plan(frame.total_len) else {
                    return ChunkStep::Reject;
                };
                if frame.index != 0
                    || frame.total_chunks != plan.chunks
                    || frame.slice_len != WAL_CHUNK_SLICE_BYTES
                {
                    return ChunkStep::Reject;
                }
                ChunkStep::Pending(PendingChunks {
                    lsn: frame.lsn,
                    epoch: frame.epoch,
                    total_len: frame.total_len,
                    total_chunks: plan.chunks,
                    next_index: 1,
                    received: WAL_CHUNK_SLICE_BYTES,
                })
            }
            (Some(p), FrameRole::Cont) => {
                let next_index = u64::from(p.next_index) + 1;
                verified! {
                    assert(p.next_index as int * 4194304 <= 4294967295 * 4194304) by (nonlinear_arith)
                        requires p.next_index as int <= 4294967295;
                }
                let expected = u64::from(p.next_index) * WAL_CHUNK_SLICE_BYTES;
                if frame.lsn != p.lsn
                    || frame.epoch != p.epoch
                    || frame.index != p.next_index
                    || next_index >= u64::from(p.total_chunks)
                    || frame.slice_len != WAL_CHUNK_SLICE_BYTES
                    || p.received != expected
                {
                    return ChunkStep::Reject;
                }
                verified! {
                    assert(p.received + WAL_CHUNK_SLICE_BYTES
                        == (p.next_index as int + 1) * (WAL_CHUNK_SLICE_BYTES as int)) by (nonlinear_arith)
                        requires p.received == p.next_index as int * (WAL_CHUNK_SLICE_BYTES as int);
                }
                ChunkStep::Pending(PendingChunks {
                    next_index: p.next_index + 1,
                    received: p.received + WAL_CHUNK_SLICE_BYTES,
                    ..p
                })
            }
            (Some(p), FrameRole::End) => {
                if frame.lsn != p.lsn
                    || frame.epoch != p.epoch
                    || frame.index != p.next_index
                    || u64::from(frame.index) + 1 != u64::from(p.total_chunks)
                    || frame.slice_len == 0
                    || frame.slice_len > WAL_CHUNK_SLICE_BYTES
                    || p.received > p.total_len
                    || frame.slice_len != p.total_len - p.received
                {
                    return ChunkStep::Reject;
                }
                ChunkStep::Complete
            }
            _ => ChunkStep::Reject,
        }
    }
}
