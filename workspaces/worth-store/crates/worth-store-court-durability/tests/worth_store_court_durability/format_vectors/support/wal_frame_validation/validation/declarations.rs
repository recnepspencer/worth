pub(crate) use worth_store_physical_format::integrity::{
    validate_wal_frame, PhysicalArtifactScope, PhysicalBlastRadius, PhysicalByteRange,
    PhysicalDamageCause, PhysicalIntegrityValidationDigest, PhysicalIntegrityValidationMechanism,
    UntrustedPhysicalArtifact, WalFrameIntegrityValidation, WalPayloadProjectionDenial,
};
pub(crate) use worth_store_physical_format::integrity_declarations::PhysicalIntegrityArtifactFamily;

pub(crate) use crate::format_vectors::sha256::independent_sha256;
pub(crate) use crate::format_vectors::wal_frame_validation::support::{
    assert_damage, assert_independent_frame_seal, assert_rejected_counters, literal, rejection,
    scope, store, CLEAN_HEX, FRAME_OFFSET,
};

pub(crate) fn intact_record(
    bytes: &[u8],
    scope: PhysicalArtifactScope,
) -> worth_store_physical_format::integrity::PhysicalIntegrityValidationRecord {
    let (validation, _) = validate_wal_frame(
        worth_store_physical_format::integrity::UntrustedPhysicalArtifact::from_bounded_bytes(
            bytes,
        ),
        scope,
    );
    let worth_store_physical_format::integrity::WalFrameIntegrityValidation::Intact(validated) =
        validation
    else {
        panic!("frozen frame must validate under a source-bound descriptive scope");
    };
    validated.into_validation_record()
}
