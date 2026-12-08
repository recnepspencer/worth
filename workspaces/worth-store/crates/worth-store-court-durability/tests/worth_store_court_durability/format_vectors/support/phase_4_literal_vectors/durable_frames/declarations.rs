pub(crate) use worth_store_physical_format::integrity_declarations::{
    families::free_space::FREE_SPACE_HEADER_INTEGRITY_DECLARATION,
    families::free_space::FREE_SPACE_MEMBERSHIP_BLOCK_INTEGRITY_DECLARATION,
    families::root::BOOTSTRAP_CATALOG_INTEGRITY_DECLARATION,
    families::root::ROOT_ROUTING_BLOCK_INTEGRITY_DECLARATION,
    families::EXTENT_CHUNK_INTEGRITY_DECLARATION, families::EXTENT_MANIFEST_INTEGRITY_DECLARATION,
    families::SEGMENT_MEMBERSHIP_INTEGRITY_DECLARATION, PhysicalIntegrityAlgorithm,
    PhysicalIntegrityArtifactFamily, PhysicalIntegrityCoverageBoundary,
    PhysicalIntegrityFormatDeclaration,
};

pub(crate) use crate::oracle::physical_format::support::literal_vectors::{
    assert_declaration, assert_literal_vector, decode_hex, DeclarationChecksumExpectation,
    LiteralChecksum, LiteralChecksumExpectation, LiteralVector,
};

pub(crate) const BOOTSTRAP: &str = concat!(
    "575253543030303101020200004000000101011830000000220000000b000000",
    "0000000000000000000000003855cee407070707070707070707070707070707",
    "0b0000000000000002000040000001010118",
);
pub(crate) const ROOT_ROUTING: &str = concat!(
    "5752535430303031080202000040000001010118300000008000000003000000",
    "0000000000000000000000002a1e7f4347000000000000000300000000000000",
    "00000100010000000b000000000000000000000000000000a1a1a1a1a1a1a1a1",
    "a1a1a1a1a1a1a1a1050000000000000002000000000000000100000000000000",
    "1300000000000000070000000000000000000000000000000050000000000000",
    "17000000000000000000000000000000",
);
pub(crate) const SEGMENT_MEMBERSHIP: &str = concat!(
    "5752535430303031090202000040000001010118300000005000000005000000",
    "000000000000000000000000f5c7e57549000000000000000500000000000000",
    "00000100010000000b0000000000000000000000000000000d00000000000000",
    "1100000000000000050000000000000006000000000000000200000001000000",
);
pub(crate) const EXTENT_MANIFEST: &str = concat!(
    "5752535430303031060202000040000001010118300000003800000005000000",
    "00000000000000000000000059cb84df22222222222222222222222222222222",
    "0700000000000000040000000000000006000000000000000040000001000000",
    "0010000000000000",
);
pub(crate) const EXTENT_CHUNK: &str = concat!(
    "5752535430303031040202000040000001010118300000004600000001000000",
    "000000000000000000000000475ad3d822222222222222222222222222222222",
    "0700000000000000040000000000000005000000000000000600000000000000",
    "00000000000000000600000000000000433945585421",
);
pub(crate) const FREE_SPACE_HEADER: &str = concat!(
    "575253543030303107020200004000000101011830000000a800000006000000",
    "0000000000000000000000000d19849706000000000000000800000000000000",
    "0200040000000000020000000000000008000000000000000a00000000000000",
    "0500000000000000020000000000000001000000000000000600000000000000",
    "0100000000000000000000003727122a01000000000000000700000000000000",
    "0000000000000000020000000000000005000000000000000500000000000000",
    "060000000000000000001000000000000010000000000000",
);
pub(crate) const FREE_SPACE_MEMBERSHIP: &str = concat!(
    "57525354303030310a0202000040000001010118300000007800000001000000",
    "0000000000000000000000003727122a08000000000000000100000000000000",
    "0000020001000000060000000000000000000000000000000100000000000000",
    "0700000000000000040000000000000002000000000000000300000000000000",
    "0200000000000000050000000000000005000000000000006400000000000000",
    "0100000000000000",
);

pub(crate) const DECLARATION_RANGES: &[(
    PhysicalIntegrityCoverageBoundary,
    PhysicalIntegrityCoverageBoundary,
)] = &[
    (
        worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::Fixed(0),
        worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::Fixed(44),
    ),
    (
        worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::Fixed(48),
        worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::ArtifactEnd,
    ),
];

pub(crate) struct Case {
    pub(crate) name: &'static str,
    pub(crate) declaration: PhysicalIntegrityFormatDeclaration,
    pub(crate) family: PhysicalIntegrityArtifactFamily,
    pub(crate) hex: &'static str,
    pub(crate) checksum: u32,
}

pub(crate) fn verify() {
    for case in cases() {
        assert_declaration(
            case.declaration,
            case.family,
            2,
            Some(2),
            &[DeclarationChecksumExpectation {
                algorithm: worth_store_physical_format::integrity_declarations::PhysicalIntegrityAlgorithm::Crc32c,
                ranges: DECLARATION_RANGES,
                field: (
                    worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::Fixed(44),
                    worth_store_physical_format::integrity_declarations::PhysicalIntegrityCoverageBoundary::Fixed(48),
                ),
            }],
        );
        let bytes = decode_hex(case.hex);
        let ranges = [(0, 44), (48, bytes.len())];
        let checksums = [LiteralChecksumExpectation {
            checksum:
                crate::oracle::physical_format::support::literal_vectors::LiteralChecksum::Crc32c(
                    case.checksum,
                ),
            ranges: &ranges,
            field: (44, 48),
        }];
        assert_literal_vector(LiteralVector {
            name: case.name,
            bytes,
            checksums: &checksums,
        });
    }
}

pub(crate) fn cases() -> [Case; 7] {
    [
        Case {
            name: "bootstrap catalog",
            declaration: BOOTSTRAP_CATALOG_INTEGRITY_DECLARATION,
            family: worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily::BootstrapCatalog,
            hex: BOOTSTRAP,
            checksum: 0xe4ce5538,
        },
        Case {
            name: "root-routing block",
            declaration: ROOT_ROUTING_BLOCK_INTEGRITY_DECLARATION,
            family: worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily::RootRoutingBlock,
            hex: ROOT_ROUTING,
            checksum: 0x437f1e2a,
        },
        Case {
            name: "segment-membership block",
            declaration: SEGMENT_MEMBERSHIP_INTEGRITY_DECLARATION,
            family: worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily::SegmentMembership,
            hex: SEGMENT_MEMBERSHIP,
            checksum: 0x75e5c7f5,
        },
        Case {
            name: "extent manifest",
            declaration: EXTENT_MANIFEST_INTEGRITY_DECLARATION,
            family: worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily::ExtentManifest,
            hex: EXTENT_MANIFEST,
            checksum: 0xdf84cb59,
        },
        Case {
            name: "extent chunk",
            declaration: EXTENT_CHUNK_INTEGRITY_DECLARATION,
            family: worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily::ExtentChunk,
            hex: EXTENT_CHUNK,
            checksum: 0xd8d35a47,
        },
        Case {
            name: "free-space header",
            declaration: FREE_SPACE_HEADER_INTEGRITY_DECLARATION,
            family: worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily::FreeSpaceHeader,
            hex: FREE_SPACE_HEADER,
            checksum: 0x9784190d,
        },
        Case {
            name: "free-space-membership block",
            declaration: FREE_SPACE_MEMBERSHIP_BLOCK_INTEGRITY_DECLARATION,
            family: worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily::FreeSpaceMembershipBlock,
            hex: FREE_SPACE_MEMBERSHIP,
            checksum: 0x2a122737,
        },
    ]
}
