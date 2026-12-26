//! The framed write-ahead log: segments, the unflushed tail and group commit.

mod frame;
mod group_commit;
mod policy;
mod segments;
mod tail;

pub(crate) use group_commit::WalLoan;
pub use policy::{AdmissionClass, WalGroupCommitPolicy};

pub(crate) use frame::{
    admit_len, decode_frames, decode_segment_header, frame_epoch_beyond, max_wire_bytes,
    segment_header_torn, strict_record, strict_record_kind, DecodedRecord, ValidatedRecord,
    CLUSTER_FRAME, SEGMENT_HEADER_BYTES,
};
pub(crate) use group_commit::{Need, WalLog, WalSettings, WalTip};
pub use segments::WAL_DIR;
pub(crate) use segments::{chain_ascends, create_segment, parse_segment, segment_name, Segment};
