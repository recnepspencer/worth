pub(crate) use crate::format_vectors::store_physical_format_support::independent_sha256;
pub(crate) use crate::format_vectors::support::checksum::checksum as independent_crc32c;
pub(crate) use worth_store_physical_format::wal_frame::{
    decode_bounded_wal_frame_v1, decode_wal_frame_v1_header, encode_wal_frame_v1,
    WalFrameV1BoundedDecodeDenial, WalFrameV1EncodeRequest, WalFrameV1SealCalculator,
    WAL_FRAME_V1_HEADER_BYTES, WAL_FRAME_V1_SEAL_OFFSET,
};

pub(crate) const HEADER_HEX: &str = "5752535457414c310100580001000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb5761ff77112";
pub(crate) const FRAME_HEX: &str = "5752535457414c310100580001000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb5761ff77112102030";
/// CRC32C over the 84 header bytes before the seal, then the payload.
pub(crate) const SEAL: u32 = 0x1271_f71f;
/// SHA-256 of the 88-byte sealed header: the frame's identity.
pub(crate) const FRAME_DIGEST_HEX: &str =
    "7382f7b23018076c08638b6a70486ec1893f410fe6a5212a6144296c5172d764";

pub(crate) fn literal(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0);
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let text = std::str::from_utf8(pair).expect("ASCII hex");
            u8::from_str_radix(text, 16).expect("literal hex byte")
        })
        .collect()
}
