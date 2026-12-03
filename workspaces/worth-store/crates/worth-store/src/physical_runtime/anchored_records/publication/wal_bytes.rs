//! Wire cost of unanchored opaque appends in an anchored member batch.
//!
//! Extent payload appears twice (redo and materialized chunk). Assign inline
//! records one whole page apiece, including its worst-case segment update;
//! co-packing only reduces the projection. These are the actual field widths
//! from canonical redo, the recovery projection and WAL envelope.

use worth_store_physical_format::integrity_declarations::families::{
    WAL_FRAME_V1_FOOTER_BYTES, WAL_FRAME_V1_HEADER_BYTES,
};
use worth_store_physical_format::{
    DURABLE_EXTENT_FRAME_HEADER_BYTES, EXTENT_ARENA_MANIFEST_FRAME_BYTES,
    EXTENT_CHUNK_METADATA_BYTES,
};

const FIELD: u64 = 8;
const RECORD_ID: u64 = 16 + 8;
const REDO_ROW: u64 = 4 + 8 + 8 + FIELD;
const ROUTE_METADATA: u64 = 7;
const EXTENT_ROUTE: u64 = FIELD + 1 + RECORD_ID + 6 * 8 + ROUTE_METADATA;
const INLINE_ROUTE: u64 = FIELD + 1 + RECORD_ID + 5 * 8 + 2 + 4 + 8 + ROUTE_METADATA;
const EXTENT_COORDINATE: u64 = 1 + RECORD_ID + 5 * 8 + 4 + 8 + 4;
const INLINE_COORDINATE: u64 = 1 + 4 * 8 + 8 + 4;
const EXTENT_MANIFEST: u64 = FIELD + 8 + 8 + 4 + FIELD + EXTENT_ARENA_MANIFEST_FRAME_BYTES as u64;
const EXTENT_CHUNK_HEADER: u64 =
    (DURABLE_EXTENT_FRAME_HEADER_BYTES + EXTENT_CHUNK_METADATA_BYTES) as u64;
const INLINE_SEGMENT_UPDATE: u64 = FIELD + 4 * 8 + 2 * 4;
const INLINE_SEGMENT_ALLOCATION: u64 = 2 * 8 + 2 * 4;

// Binding uses twelve length-prefixed fields and fixed attempt/group/LSN
// counters. The domain is the same persisted attempt binding as the encoder.
const ATTEMPT_BINDING: u64 = 12 * FIELD
    + worth_store_wal::PHYSICAL_MUTATION_ATTEMPT_BINDING_DOMAIN.len() as u64
    + 9 * 32
    + 16
    + 7 * 8
    + 2 * 4;
const ROOT_STATE_MAX: u64 = 8 + 1 + 2 + 8 + 1 + RECORD_ID + 1 + 16;
const RECOVERY_PROJECTION: u64 = FIELD
    + b"store.physical.recovery-projection.v17".len() as u64
    + 8
    + FIELD
    + ROOT_STATE_MAX
    + 6 * FIELD
    + 1
    + 1;
const REDO_ENVELOPE: u64 = FIELD + b"store.physical.wal.canonical-redo.v3".len() as u64 + 8 + FIELD;
const MEMBER_ENVELOPE: u64 = (WAL_FRAME_V1_HEADER_BYTES + WAL_FRAME_V1_FOOTER_BYTES) as u64
    + 2 * FIELD
    + ATTEMPT_BINDING
    + REDO_ENVELOPE
    + RECOVERY_PROJECTION;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct MemberWalBudget {
    segment: u64,
    page: u64,
}

impl MemberWalBudget {
    pub(super) const fn new(segment: u64, page: u32) -> Self {
        Self {
            segment,
            page: page as u64,
        }
    }

    pub(super) const fn record_bytes(self, length: u64, extent: bool) -> u64 {
        let row = REDO_ROW + FIELD + RECORD_ID;
        if extent {
            let chunks = length.div_ceil(self.page - EXTENT_CHUNK_HEADER);
            row + EXTENT_ROUTE
                + EXTENT_MANIFEST
                + 2 * length
                + chunks * (EXTENT_CHUNK_HEADER + chunk_fields(EXTENT_COORDINATE))
        } else {
            row + INLINE_ROUTE
                + INLINE_SEGMENT_UPDATE
                + INLINE_SEGMENT_ALLOCATION
                + length
                + self.page
                + chunk_fields(INLINE_COORDINATE)
        }
    }

    pub(super) const fn fits(self, used: u64, added: u64) -> bool {
        used.saturating_add(added) <= self.segment.saturating_sub(MEMBER_ENVELOPE)
    }
}

const fn chunk_fields(coordinate: u64) -> u64 {
    // Redo target has length + coordinate + digest. Recovery includes the
    // frame entry length, coordinate, and the materialized frame's length.
    FIELD + coordinate + 32 + FIELD + coordinate + FIELD
}
