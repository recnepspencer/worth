pub(crate) use crate::format_vectors::literal_vectors::checkpoint_validation::{
    BINDING, BINDING_COMPACTION, DIRTY_BASIS, FOOTER, HEADER,
};
pub(crate) use worth_store_physical_format::integrity::*;
pub(crate) use {
    crate::format_vectors::checkpoint_validation::support::binding_scope,
    crate::format_vectors::checkpoint_validation::support::compaction_scope,
    crate::format_vectors::checkpoint_validation::support::dirty_scope,
    crate::format_vectors::checkpoint_validation::support::field_range,
    crate::format_vectors::checkpoint_validation::support::footer_scope,
    crate::format_vectors::checkpoint_validation::support::header_scope_staged,
    crate::format_vectors::checkpoint_validation::support::identity,
    crate::format_vectors::checkpoint_validation::support::reseal_record,
    crate::format_vectors::checkpoint_validation::support::store, std::num::NonZeroU64,
    worth_store_physical_format::integrity::PhysicalArtifactScope,
    worth_store_physical_format::integrity::PhysicalDamageCause,
    worth_store_physical_format::integrity::PhysicalIntegrityRejection,
    worth_store_physical_format::integrity::UntrustedPhysicalArtifact,
    worth_store_physical_format::PhysicalCheckpointIdentity,
};

pub(crate) fn inspect(
    validator: &mut PhysicalIntegrityScrubValidator,
    scope: PhysicalArtifactScope,
    bytes: &[u8],
) -> PhysicalIntegrityObservationOutcome {
    let (inspection, counters) = validator.inspect(PhysicalIntegrityScrubWindow::new(
        0,
        scope,
        worth_store_physical_format::integrity::UntrustedPhysicalArtifact::from_bounded_bytes(
            bytes,
        ),
    ));
    assert_eq!(counters.inspected_frames(), 1);
    assert_eq!(counters.inspected_bytes(), bytes.len() as u64);
    inspection.outcome()
}

pub(crate) fn prefix(validator: &mut PhysicalIntegrityScrubValidator) {
    for (scope, bytes) in [
        (header_scope_staged(), HEADER.as_slice()),
        (dirty_scope(identity()), DIRTY_BASIS.as_slice()),
        (compaction_scope(identity()), BINDING_COMPACTION.as_slice()),
        (
            binding_scope(identity(), BINDING.len() as u64),
            BINDING.as_slice(),
        ),
    ] {
        assert!(matches!(
            inspect(validator, scope, bytes),
            PhysicalIntegrityObservationOutcome::Intact(_)
        ));
    }
}
