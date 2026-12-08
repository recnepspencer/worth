use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalManifestCapacityTransition,
    PhysicalMutationIdempotencyMaterial, PhysicalMutationPreparationSuccess,
    PreparedPhysicalMutation, RecordAppendBatch, ServingPhysicalRuntime,
};
use worth_store_testkit_store::durable_publication::wal_data::prepare_single;

pub(crate) fn prepare_materialized_append(
    serving: &ServingPhysicalRuntime,
    placement: AdmittedRecordPlacementPolicy,
    key: [u8; 32],
    payload: &[u8],
) -> PreparedPhysicalMutation {
    // Request root reconstruction so this mutation performs both data settlement
    // and root publication before completing. Ordinary appends commit WAL-first.
    match prepare_single(
        &serving.record_submission(),
        placement,
        PhysicalManifestCapacityTransition::ReconstructToRequested,
        PhysicalMutationIdempotencyMaterial::new(key),
        RecordAppendBatch::try_from_iter([payload]).unwrap(),
    )
    .into_raw()
    {
        TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) => {
            prepared
        }
        _ => panic!("fixture must prepare a materializing append"),
    }
}
