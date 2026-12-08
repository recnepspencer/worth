//! Canonical `WRSTWAL1` byte grammar and its single-pass CRC32C seal.
//!
//! This module interprets and constructs bytes. It does not perform file I/O,
//! establish prefix continuity, bind Store authority, or select recovery policy.

mod assembly;
mod bounded_decode;
mod encode;
mod header;
mod identity;
mod seal;

pub use assembly::{SealedWalFrameV1, WalFrameV1Assembly, WalFrameV1Coordinates};
pub use encode::{
    encode_admitted_wal_frame_v1, encode_wal_frame_v1, EncodedWalFrameV1, WalFrameV1EncodeRequest,
};
pub(crate) use header::admit_magic_prefix;
pub use header::admit_magic_prefix as validate_wal_v1_magic_prefix;
pub use header::{decode_wal_frame_v1_header, WalFrameV1Denial, WalFrameV1Header};
pub use identity::WalSegmentIdentity;
pub use seal::{wal_frame_v1_declared_identity_digest, WalFrameV1SealCalculator};

pub use crate::integrity_declarations::families::{
    WAL_FRAME_V1_HEADER_BYTES, WAL_FRAME_V1_SEAL_OFFSET, WAL_FRAME_V1_VERSION,
};
pub use bounded_decode::{
    decode_bounded_wal_frame_v1, BoundedWalFrameV1, WalFrameV1BoundedDecodeDenial,
};

#[cfg(test)]
mod single_pass_tests;
