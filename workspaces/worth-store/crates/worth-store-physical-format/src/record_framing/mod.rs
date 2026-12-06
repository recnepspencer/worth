pub(crate) mod crc32c;
#[cfg(feature = "certification-test-authority")]
pub use crc32c::certification_crc32c_invocations;
mod crc32c_zero_extension;
mod durable_frame;
#[cfg(test)]
mod durable_frame_artifact_checksum;
#[cfg(test)]
mod durable_frame_canonicality;
#[cfg(test)]
mod durable_frame_restamp;
mod framing;

pub use durable_frame::{
    decode_data_frame_page_lsn, encode_data_frame_page_lsn, restamp_data_frame_page_lsn,
    sealed_frame_artifact_checksum, DurableFrameDenial, DurableFrameKind, PhysicalPageLsn,
    DIRECTORY_BOUND_MAINTENANCE_ROOT_SCHEMA, FRAME_HEADER_BYTES as DURABLE_FRAME_HEADER_BYTES,
    FRAME_SCHEMA, MAINTENANCE_ROOT_SCHEMA, QUARANTINE_BOUND_MAINTENANCE_ROOT_SCHEMA,
    SELECTED_ROUTE_SCHEMA, TIER_ANCHORED_MAINTENANCE_ROOT_SCHEMA,
};
pub(crate) use durable_frame::{
    decode_frame as decode_durable_frame, encode_frame as encode_durable_frame,
    encode_frame_in_reserved as encode_durable_frame_in_reserved,
    encode_frame_schema as encode_durable_frame_schema,
    initialize_frame as initialize_durable_frame,
    initialize_frame_reusing as initialize_durable_frame_reusing,
    reseal_frame as reseal_durable_frame,
};

pub fn durable_artifact_checksum(bytes: &[u8]) -> u32 {
    crc32c::checksum(&[bytes])
}
pub use framing::*;
