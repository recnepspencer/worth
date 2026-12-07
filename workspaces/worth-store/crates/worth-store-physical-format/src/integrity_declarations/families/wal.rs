use crate::integrity_declarations::{
    PhysicalIntegrityAlgorithm, PhysicalIntegrityArtifactFamily,
    PhysicalIntegrityChecksumDeclaration, PhysicalIntegrityChecksumField,
    PhysicalIntegrityCoverageBoundary as Boundary, PhysicalIntegrityCoveredRange,
    PhysicalIntegrityFormatDeclaration, PhysicalIntegrityFormatVersion,
};

pub const WAL_FRAME_V1_VERSION: u16 = 1;
pub const WAL_FRAME_V1_HEADER_BYTES: usize = 88;
/// Offset of the 4-byte CRC32C seal, the last header field.
pub const WAL_FRAME_V1_SEAL_OFFSET: usize = 84;

/// The seal covers every header byte before it, then the payload.
const SEAL_RANGES: &[PhysicalIntegrityCoveredRange] = &[
    PhysicalIntegrityCoveredRange::new(
        Boundary::Fixed(0),
        Boundary::Fixed(WAL_FRAME_V1_SEAL_OFFSET as u64),
    ),
    PhysicalIntegrityCoveredRange::new(
        Boundary::Fixed(WAL_FRAME_V1_HEADER_BYTES as u64),
        Boundary::PayloadEnd,
    ),
];
const CHECKSUMS: &[PhysicalIntegrityChecksumDeclaration] =
    &[PhysicalIntegrityChecksumDeclaration::new(
        PhysicalIntegrityAlgorithm::Crc32c,
        SEAL_RANGES,
        PhysicalIntegrityChecksumField::new(
            Boundary::Fixed(WAL_FRAME_V1_SEAL_OFFSET as u64),
            Boundary::Fixed(WAL_FRAME_V1_HEADER_BYTES as u64),
        ),
    )];

pub const WAL_FRAME_INTEGRITY_DECLARATION: PhysicalIntegrityFormatDeclaration =
    PhysicalIntegrityFormatDeclaration::new(
        PhysicalIntegrityArtifactFamily::WalFrame,
        PhysicalIntegrityFormatVersion::new(WAL_FRAME_V1_VERSION, None),
        CHECKSUMS,
    );
