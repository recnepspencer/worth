pub(crate) use worth_store_physical_format::integrity::{
    validate_wal_frame, PhysicalArtifactScope, PhysicalBlastRadius, PhysicalByteRange,
    PhysicalDamageCause, PhysicalDamageLocalization, PhysicalFormatField,
    PhysicalIntegrityObservationCounters, PhysicalIntegrityRejection,
    PhysicalIntegrityRejectionClass, UntrustedPhysicalArtifact, WalFrameIntegrityValidation,
};
pub(crate) use worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily;
pub(crate) use worth_store_physical_format::store_namespace::{
    ProposedStoreIdentity, StableStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceVersion,
};
pub(crate) use worth_store_physical_format::WalSegmentIdentity;

pub(crate) use crate::format_vectors::checksum_oracles::crc32c as independent_crc32c;
pub(crate) use crate::format_vectors::sha256::independent_sha256;

pub(crate) const FRAME_OFFSET: u64 = 8_192;
pub(crate) const CLEAN_HEX: &str = "5752535457414c310100580001000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb5761ff77112102030";
pub(crate) const SEGMENT_HEX: &str = "5752535457414c310100580002000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb5766badf088102030";
pub(crate) const GENERATION_HEX: &str = "5752535457414c310100580001000000000000000300000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb57643cf406d102030";
pub(crate) const LSN_HEX: &str = "5752535457414c310100580001000000000000000200000000000000040000000000000003000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb57681f26d30102030";
pub(crate) const LENGTH_HEX: &str = "5752535457414c310100580001000000000000000200000000000000030000000000000004000000000000000400000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb576fbbec4e3102030";
pub(crate) const VERSION_HEX: &str = "5752535457414c310200580001000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb576871b662d102030";
pub(crate) const HEADER_LENGTH_HEX: &str = "5752535457414c310100590001000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb5765f6e26a8102030";
pub(crate) const SEAL_HEX: &str = "5752535457414c310100580001000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb5761ef77112102030";
pub(crate) const HEADER_PREFIX_BYTE_HEX: &str = "5752535457414c310100580001000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55ceba3c413a084473b6e80a549d48106af3439bbdf5c76eb5761ff77112102030";
pub(crate) const PAYLOAD_BYTE_HEX: &str = "5752535457414c310100580001000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb5761ff77112112030";
pub(crate) const MAGIC_HEX: &str = "5652535457414c310100580001000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb5761ff77112102030";
pub(crate) const ZERO_SEGMENT_HEX: &str = "5752535457414c310100580000000000000000000200000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb57633c10e64102030";
pub(crate) const ZERO_GENERATION_HEX: &str = "5752535457414c310100580001000000000000000000000000000000030000000000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a084473b6e80a549d48106af3439bbdf5c76eb576a78713ec102030";

pub(crate) fn literal(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0);
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16)
                .expect("frozen vector contains a hex byte")
        })
        .collect()
}

/// The frame's CRC32C seal covers the 84 header bytes before it, then the
/// payload.
pub(crate) fn assert_independent_frame_seal(bytes: &[u8]) {
    let covered = [&bytes[..84], &bytes[88..]].concat();
    assert_eq!(independent_crc32c(&covered).to_le_bytes(), bytes[84..88]);
}

pub(crate) fn store(byte: u8) -> StableStoreIdentity {
    worth_store_physical_format::store_namespace::StoreNamespaceIdentityRecord::new(
        worth_store_physical_format::store_namespace::StoreNamespaceVersion::CURRENT,
        worth_store_physical_format::store_namespace::ProposedStoreIdentity::from_nonzero_bytes(
            [byte; 16],
        )
        .unwrap(),
    )
    .published_identity()
}

pub(crate) fn scope(
    store_byte: u8,
    segment: u64,
    generation: u64,
    length: u64,
) -> PhysicalArtifactScope {
    worth_store_physical_format::integrity::PhysicalArtifactScope::wal_frame(
        store(store_byte),
        worth_store_physical_format::WalSegmentIdentity::new(segment, generation).unwrap(),
        worth_store_physical_format::integrity::PhysicalByteRange::new(FRAME_OFFSET, length)
            .unwrap(),
    )
}

pub(crate) fn rejection(
    bytes: &[u8],
    scope: PhysicalArtifactScope,
) -> (
    PhysicalIntegrityRejection,
    PhysicalIntegrityObservationCounters,
) {
    match validate_wal_frame(
        worth_store_physical_format::integrity::UntrustedPhysicalArtifact::from_bounded_bytes(
            bytes,
        ),
        scope,
    ) {
        (
            worth_store_physical_format::integrity::WalFrameIntegrityValidation::Rejected(
                rejection,
            ),
            counters,
        ) => (rejection, counters),
        (worth_store_physical_format::integrity::WalFrameIntegrityValidation::Intact(_), _) => {
            panic!("WAL vector unexpectedly validated")
        }
    }
}

pub(crate) fn assert_damage(
    rejection: PhysicalIntegrityRejection,
    scope: PhysicalArtifactScope,
    cause: PhysicalDamageCause,
    offset: u64,
    length: u64,
    field: Option<PhysicalFormatField>,
    blast_radius: PhysicalBlastRadius,
) {
    assert_eq!(
        rejection,
        worth_store_physical_format::integrity::PhysicalIntegrityRejection::Damaged(
            worth_store_physical_format::integrity::PhysicalDamageLocalization::new(
                scope,
                cause,
                worth_store_physical_format::integrity::PhysicalByteRange::new(
                    FRAME_OFFSET + offset,
                    length
                )
                .unwrap(),
                field,
                blast_radius,
            )
        )
    );
}

pub(crate) fn assert_rejected_counters(
    counters: PhysicalIntegrityObservationCounters,
    bytes: u64,
    cause: PhysicalDamageCause,
) {
    assert_eq!(counters.family(), worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily::WalFrame);
    assert_eq!(
        (counters.inspected_frames(), counters.inspected_bytes()),
        (1, bytes)
    );
    assert_eq!(
        (counters.intact_frames(), counters.rejected_frames()),
        (0, 1)
    );
    assert_eq!(
        counters.rejected_for(
            worth_store_physical_format::integrity::PhysicalIntegrityRejectionClass::Damaged(cause)
        ),
        1
    );
}
