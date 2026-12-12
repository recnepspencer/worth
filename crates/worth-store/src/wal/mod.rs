//! The framed write-ahead log: segments, the unflushed tail and group commit.

mod frame;
mod group_commit;
mod policy;
mod segments;
mod tail;

pub(crate) use group_commit::WalLoan;
pub use policy::WalGroupCommitPolicy;

pub(crate) use frame::{
    decode_frames, decode_segment_header, frame_epoch_beyond, segment_header_torn, strict_frame,
    strict_kind, DecodedFrame, RecordPayload, CLUSTER_FRAME, SEGMENT_HEADER_BYTES,
};
pub(crate) use group_commit::{History, Need, WalLog, WalSettings, WalTip};
pub(crate) use segments::{
    chain_ascends, create_segment, parse_segment, segment_name, Segment, WAL_DIR,
};
