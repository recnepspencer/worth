pub(crate) use tempfile::tempdir;
pub(crate) use worth_proof::TransitionOutcome;
pub(crate) use worth_store_testkit_store::physical_work::record_read_cleanup::await_live_work_cleanup;
pub(crate) use {
    worth_store::physical_runtime::PhysicalWorkPreEffectDenial,
    worth_store::physical_runtime::PhysicalWorkSubmissionOutcome,
    worth_store::physical_runtime::PhysicalWorkSubmissionReceipt,
};

pub(crate) use {
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::runtime::serving_from_initialization_with_work_profile,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::runtime::serving_from_open_with_work_profile,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::semantic_work::family_locality_fixture,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::semantic_work::work_fixture,
};

pub(crate) fn success(outcome: PhysicalWorkSubmissionOutcome) -> PhysicalWorkSubmissionReceipt {
    match outcome.into_raw() {
        worth_proof::TransitionOutcome::Success(receipt) => receipt,
        outcome => panic!("physical work should be declared: {outcome:?}"),
    }
}

pub(crate) fn ready_read(
    serving: &worth_store::physical_runtime::ServingPhysicalRuntime,
    request: worth_store::physical_runtime::PhysicalReadWorkRequest,
) -> worth_store::physical_runtime::ReadyPhysicalWork {
    let admitted = serving
        .admit_physical_work(success(serving.physical_read_submission().submit(request)))
        .unwrap();
    serving.request_physical_work(admitted).unwrap()
}

pub(crate) fn readiness_descriptors(
    ready: &worth_store::physical_runtime::ReadyPhysicalWork,
) -> (
    worth_store::physical_runtime::PhysicalSignalAspectBindingDigest,
    worth_store::physical_runtime::PhysicalWorkSignalFamily,
    [u8; 32],
) {
    (
        ready.authority().binding(),
        ready.authority().signal_family(),
        *ready.authority().scope_digest(),
    )
}
