pub(crate) use worth_store_physical_format::integrity_declarations::{
    families::WAL_FRAME_INTEGRITY_DECLARATION, PhysicalIntegrityAlgorithm,
    PhysicalIntegrityArtifactFamily, PhysicalIntegrityCoverageBoundary,
};

pub(crate) use crate::oracle::physical_format::support::literal_vectors::{
    assert_declaration, assert_literal_vector, decode_hex, DeclarationChecksumExpectation,
    LiteralChecksum, LiteralChecksumExpectation, LiteralVector,
};

pub(crate) const FRAME_HEX: &str = concat!(
    "5752535457414c31010058000100000000000000020000000000000003000000",
    "0000000004000000000000000300000000000000d675c4a7b3dc55cebb3c413a",
    "084473b6e80a549d48106af3439bbdf5c76eb5761ff77112102030",
);
/// CRC32C over the 84 header bytes before the seal, then the payload.
pub(crate) const SEAL: u32 = 0x1271_f71f;
pub(crate) const DECLARATION_SEAL_RANGES: &[(
    PhysicalIntegrityCoverageBoundary,
    PhysicalIntegrityCoverageBoundary,
)] = &[
    (
        worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::Fixed(0),
        worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::Fixed(84),
    ),
    (
        worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::Fixed(88),
        worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::PayloadEnd,
    ),
];

pub(crate) fn verify() {
    assert_declaration(
        WAL_FRAME_INTEGRITY_DECLARATION,
        worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily::WalFrame,
        1,
        None,
        &[DeclarationChecksumExpectation {
            algorithm: worth_store_physical_format::integrity_declarations::PhysicalIntegrityAlgorithm::Crc32c,
            ranges: DECLARATION_SEAL_RANGES,
            field: (
                worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::Fixed(84),
                worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::Fixed(88),
            ),
        }],
    );
    let bytes = decode_hex(FRAME_HEX);
    assert_eq!(bytes.len(), 91);
    const SEAL_RANGES: &[(usize, usize)] = &[(0, 84), (88, 91)];
    const CHECKSUMS: &[LiteralChecksumExpectation<'static>] = &[LiteralChecksumExpectation {
        checksum: crate::oracle::physical_format::support::literal_vectors::LiteralChecksum::Crc32c(
            SEAL,
        ),
        ranges: SEAL_RANGES,
        field: (84, 88),
    }];
    assert_literal_vector(LiteralVector {
        name: "WAL v1 frame",
        bytes,
        checksums: CHECKSUMS,
    });
}
