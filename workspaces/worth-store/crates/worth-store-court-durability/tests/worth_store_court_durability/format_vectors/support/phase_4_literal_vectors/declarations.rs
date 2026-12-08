pub(crate) fn checkpoint_stream() -> Vec<u8> {
    use crate::format_vectors::phase_4_literal_vectors::checkpoint_records::{
        BINDING, BINDING_COMPACTION, DIRTY_BASIS, FOOTER, HEADER,
    };
    [HEADER, DIRTY_BASIS, BINDING_COMPACTION, BINDING, FOOTER]
        .into_iter()
        .flat_map(crate::oracle::physical_format::support::literal_vectors::decode_hex)
        .collect()
}

pub(crate) fn pending_operation() -> Vec<u8> {
    crate::oracle::physical_format::support::literal_vectors::decode_hex(
        crate::format_vectors::phase_4_literal_vectors::physical_work_obligation::OPERATION_3_HEX,
    )
}

pub(crate) fn routing_block() -> Vec<u8> {
    crate::oracle::physical_format::support::literal_vectors::decode_hex(
        crate::format_vectors::phase_4_literal_vectors::durable_frames::ROOT_ROUTING,
    )
}

pub(crate) fn bootstrap_catalog() -> Vec<u8> {
    crate::oracle::physical_format::support::literal_vectors::decode_hex(
        crate::format_vectors::phase_4_literal_vectors::durable_frames::BOOTSTRAP,
    )
}

pub(crate) fn wal_range(segment: u64, start: u64, end: u64) -> Vec<u8> {
    let mut bytes = crate::oracle::physical_format::support::literal_vectors::decode_hex(
        crate::format_vectors::phase_4_literal_vectors::wal_frame::FRAME_HEX,
    );
    bytes[12..20].copy_from_slice(&segment.to_le_bytes());
    bytes[28..36].copy_from_slice(&start.to_le_bytes());
    bytes[36..44].copy_from_slice(&end.to_le_bytes());
    // Reseal: the `WRSTWAL1` seal is CRC32C over header[..84] then payload.
    let seal = crate::oracle::physical_format::support::literal_vectors::crc32c(&[
        &bytes[..84],
        &bytes[88..],
    ]);
    bytes[84..88].copy_from_slice(&seal.to_le_bytes());
    bytes
}
