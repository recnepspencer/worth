//! The framed write-ahead log: segments, the unflushed tail and group commit.

mod frame;
mod group_commit;
mod segments;
mod tail;

pub use group_commit::WalGroupCommitPolicy;

pub(crate) use frame::{
    decode_frames, decode_segment_header, frame_epoch_beyond, segment_header_torn,
    MAX_RECORD_BYTES, SEGMENT_HEADER_BYTES,
};
pub(crate) use group_commit::{create_segment, Need, WalLog, WalSettings, WalTip};
pub(crate) use segments::{chain_ascends, parse_segment, segment_name, Segment, WAL_DIR};
