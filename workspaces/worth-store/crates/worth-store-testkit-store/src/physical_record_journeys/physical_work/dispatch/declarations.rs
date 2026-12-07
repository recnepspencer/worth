pub use tempfile::tempdir;
pub use worth_foundational::FoundationalPerformanceWorkClass;
pub use worth_proof::TransitionOutcome;
pub use {
    worth_store::physical_runtime::PhysicalDispatchDenial,
    worth_store::physical_runtime::PhysicalDispatchRoute,
    worth_store::physical_runtime::PhysicalEffectObligation,
    worth_store::physical_runtime::PhysicalWorkOperationFamily,
    worth_store::physical_runtime::PhysicalWorkPreEffectDenial,
};

pub use {
    crate::physical_record_journeys::physical_work::fixture::runtime::serving_from_initialization_with_work_profile,
    crate::physical_record_journeys::physical_work::fixture::semantic_work::work_fixture,
};

pub fn ready_work(
    serving: &worth_store::physical_runtime::ServingPhysicalRuntime,
    request: worth_store::physical_runtime::PhysicalMutationWorkRequest,
) -> worth_store::physical_runtime::ReadyPhysicalWork {
    let receipt = match serving
        .physical_mutation_submission()
        .submit(request)
        .into_raw()
    {
        worth_proof::TransitionOutcome::Success(receipt) => receipt,
        outcome => panic!("physical work should declare: {outcome:?}"),
    };
    let admitted = serving.admit_physical_work(receipt).unwrap();
    serving.request_physical_work(admitted).unwrap()
}

pub fn ready_read_work(
    serving: &worth_store::physical_runtime::ServingPhysicalRuntime,
    request: worth_store::physical_runtime::PhysicalReadWorkRequest,
) -> worth_store::physical_runtime::ReadyPhysicalWork {
    let receipt = match serving
        .physical_read_submission()
        .submit(request)
        .into_raw()
    {
        worth_proof::TransitionOutcome::Success(receipt) => receipt,
        outcome => panic!("physical work should declare: {outcome:?}"),
    };
    let admitted = serving.admit_physical_work(receipt).unwrap();
    serving.request_physical_work(admitted).unwrap()
}

/// Admits one declared record write on the record-write dispatch route.
pub fn admitted_write(
    serving: &worth_store::physical_runtime::ServingPhysicalRuntime,
    request: worth_store::physical_runtime::PhysicalMutationWorkRequest,
) -> worth_store::physical_runtime::ResourceAdmittedPhysicalWork {
    serving
        .admit_physical_dispatch(
            ready_work(serving, request),
            PhysicalDispatchRoute::RecordWrite,
        )
        .unwrap()
}

/// Admits one declared record read on the record-read dispatch route.
pub fn admitted_read(
    serving: &worth_store::physical_runtime::ServingPhysicalRuntime,
    request: worth_store::physical_runtime::PhysicalReadWorkRequest,
) -> worth_store::physical_runtime::ResourceAdmittedPhysicalWork {
    serving
        .admit_physical_dispatch(
            ready_read_work(serving, request),
            PhysicalDispatchRoute::RecordRead,
        )
        .unwrap()
}
