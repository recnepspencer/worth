pub(crate) use worth_store_physical_format::integrity::{
    validate_free_space_header, FreeSpaceHeaderIntegrityValidation, PhysicalBlastRadius,
    PhysicalDamageCause, PhysicalFormatField, PhysicalIntegrityRejectionClass,
    UntrustedPhysicalArtifact,
};

pub(crate) use crate::format_vectors::support::free_space_validation::{
    assert_damage, assert_rejected_counters, header_scope, range, reseal, store, HEADER_LITERAL,
    HEADER_SEAL,
};

pub(crate) fn assert_header_localization(
    bytes: &[u8],
    scope: worth_store_physical_format::integrity::PhysicalArtifactScope,
    cause: PhysicalDamageCause,
    offset: u64,
    length: u64,
    field: PhysicalFormatField,
) {
    let (
        worth_store_physical_format::integrity::FreeSpaceHeaderIntegrityValidation::Rejected(
            rejection,
        ),
        counters,
    ) = validate_free_space_header(
        worth_store_physical_format::integrity::UntrustedPhysicalArtifact::from_bounded_bytes(
            bytes,
        ),
        scope,
    )
    else {
        panic!("damaged header validated");
    };
    assert_damage(
        rejection,
        scope,
        cause,
        range(scope, offset, length),
        Some(field),
        worth_store_physical_format::integrity::PhysicalBlastRadius::ReachableSubtree,
    );
    assert_rejected_counters(
        counters,
        worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily::FreeSpaceHeader,
        bytes.len() as u64,
        worth_store_physical_format::integrity::PhysicalIntegrityRejectionClass::Damaged(cause),
    );
}
