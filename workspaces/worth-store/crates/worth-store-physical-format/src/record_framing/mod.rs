pub(crate) mod crc32c;
#[cfg(feature = "certification-test-authority")]
pub use crc32c::certification_crc32c_invocations;
mod data_frame;
mod durable_frame;
#[cfg(test)]
mod durable_frame_canonicality;
mod framing;

pub use data_frame::{SealedDataFrame, UnsealedDataFrame};
pub use durable_frame::{
    decode_data_frame_page_lsn, durable_frame_seal, encode_data_frame_page_lsn, DurableFrameDenial,
    DurableFrameKind, PhysicalPageLsn, FRAME_HEADER_BYTES as DURABLE_FRAME_HEADER_BYTES,
    FRAME_SCHEMA, SELECTED_ROUTE_SCHEMA, STORE_FORMAT_VERSION,
};
pub(crate) use durable_frame::{
    decode_frame as decode_durable_frame, encode_frame as encode_durable_frame,
    encode_frame_in_reserved as encode_durable_frame_in_reserved,
    encode_frame_schema as encode_durable_frame_schema,
    initialize_frame as initialize_durable_frame,
    initialize_frame_reusing as initialize_durable_frame_reusing, seal_frame as seal_durable_frame,
    stored_page_lsn as durable_frame_page_lsn,
    write_unsealed_header as write_unsealed_durable_header,
};

pub fn durable_artifact_checksum(bytes: &[u8]) -> u32 {
    crc32c::checksum(&[bytes])
}
pub use framing::*;
