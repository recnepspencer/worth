#[allow(unused_imports)]
use crate::format_vectors::page_validation::literal_vectors::*;

#[test]
fn independent_literal_page_vectors_cover_each_declared_size() {
    let vectors = [
        (
            worth_store_physical_format::PhysicalPageSizeClass::KiB16,
            [2, 0, 0, 64, 0, 0, 1, 1, 1, 24],
            0x812b_8b06_u32,
        ),
        (
            worth_store_physical_format::PhysicalPageSizeClass::KiB32,
            [2, 0, 0, 128, 0, 0, 1, 1, 1, 24],
            0x9900_789f_u32,
        ),
        (
            worth_store_physical_format::PhysicalPageSizeClass::KiB64,
            [2, 0, 0, 0, 1, 0, 1, 1, 1, 24],
            0xa2af_89f5_u32,
        ),
    ];
    for (page_size, format_bytes, expected_checksum) in vectors {
        let bytes = literal_page(page_size, format_bytes, expected_checksum);
        let identity = page(0x0102_0304_0506_0708, 0x1112_1314_1516_1718, 11);
        let scope = page_scope(store(0x44), page_size, identity);
        let (validation, _) = validate_inline_page(
            worth_store_physical_format::integrity::UntrustedPhysicalArtifact::from_bounded_bytes(
                &bytes,
            ),
            scope,
        );
        let worth_store_physical_format::integrity::InlinePageIntegrityValidation::Intact(
            validated,
        ) = validation
        else {
            panic!("independent literal page rejected at {page_size:?}");
        };
        assert_eq!(validated.page_identity(), identity);
        assert_eq!(validated.slot_count(), 1);
        assert_eq!(validated.free_bytes(), page_size.bytes() - 48 - 24 - 40 - 3);
    }
}
