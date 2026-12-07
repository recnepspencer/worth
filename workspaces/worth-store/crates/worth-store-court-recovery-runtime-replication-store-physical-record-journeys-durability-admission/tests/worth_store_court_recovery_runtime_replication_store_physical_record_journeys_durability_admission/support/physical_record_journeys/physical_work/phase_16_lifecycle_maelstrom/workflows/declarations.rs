pub(crate) use worth_foundational::FoundationalPerformanceWorkClass;
pub(crate) use worth_proof::TransitionOutcome;
pub(crate) use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;
pub(crate) use {
    worth_store::physical_runtime::PhysicalDispatchDenial,
    worth_store::physical_runtime::PhysicalDispatchRoute,
    worth_store::physical_runtime::PhysicalExecutorCommand,
    worth_store::physical_runtime::PhysicalMutationWorkRequest,
    worth_store::physical_runtime::PhysicalReadWorkRequest,
    worth_store::physical_runtime::PhysicalWorkEffectFate,
    worth_store::physical_runtime::PhysicalWorkRecoveryDisposition,
    worth_store::physical_runtime::PhysicalWritebackExecution,
    worth_store::physical_runtime::ReadyPhysicalWork,
    worth_store::physical_runtime::ResourceAdmittedPhysicalWork,
    worth_store::physical_runtime::ServingPhysicalRuntime,
};
pub(crate) use {
    worth_store_physical_format::RecordArtifactFile,
    worth_store_physical_format::RecordFrameCoordinate,
};

pub(crate) fn ready_read(
    serving: &ServingPhysicalRuntime,
    request: PhysicalReadWorkRequest,
) -> ReadyPhysicalWork {
    let receipt = match serving
        .physical_read_submission()
        .submit(request)
        .into_raw()
    {
        worth_proof::TransitionOutcome::Success(receipt) => receipt,
        outcome => panic!("Phase 16 read submission should succeed: {outcome:?}"),
    };
    let admitted = serving.admit_physical_work(receipt).unwrap();
    serving.request_physical_work(admitted).unwrap()
}

pub(crate) fn ready_write(
    serving: &ServingPhysicalRuntime,
    request: PhysicalMutationWorkRequest,
) -> ReadyPhysicalWork {
    let receipt = match serving
        .physical_mutation_submission()
        .submit(request)
        .into_raw()
    {
        worth_proof::TransitionOutcome::Success(receipt) => receipt,
        outcome => panic!("Phase 16 write submission should succeed: {outcome:?}"),
    };
    let admitted = serving.admit_physical_work(receipt).unwrap();
    serving.request_physical_work(admitted).unwrap()
}

pub(crate) fn admit_read(
    serving: &ServingPhysicalRuntime,
    ready: ReadyPhysicalWork,
) -> ResourceAdmittedPhysicalWork {
    serving
        .admit_physical_dispatch(ready, PhysicalDispatchRoute::RecordRead)
        .unwrap()
}

/// Offers ready read work on the record-write route; dispatch refuses it
/// before any effect and releases the work before dispatch.
pub(crate) fn deny_dispatch_route(
    serving: &ServingPhysicalRuntime,
    request: PhysicalReadWorkRequest,
) -> worth_store::physical_runtime::PhysicalWorkIdentity {
    let ready = ready_read(serving, request);
    let identity = ready.intent().identity();
    assert!(matches!(
        serving.admit_physical_dispatch(ready, PhysicalDispatchRoute::RecordWrite),
        Err(PhysicalDispatchDenial::RouteMismatch { .. })
    ));
    identity
}

/// A pre-effect backend failure settles the first write as proven no-effect;
/// a fresh submission of the same request then completes exactly once.
pub(crate) fn resubmit_write_after_pre_effect_failure(
    serving: &ServingPhysicalRuntime,
    ready: ReadyPhysicalWork,
    request: PhysicalMutationWorkRequest,
    payload: &[u8],
) -> worth_store::physical_runtime::PhysicalWorkIdentity {
    let admitted = admit_write(serving, ready);
    let failed_identity = admitted.intent().identity();
    let command =
        worth_store::physical_runtime::PhysicalExecutorCommand::exact_write(admitted, payload)
            .unwrap();
    let outcome = serving.execute_physical_work(command).unwrap();
    assert_eq!(
        outcome.settled().evidence().fate(),
        worth_store::physical_runtime::PhysicalWorkEffectFate::ProvenNoEffect
    );
    let admitted = admit_write(serving, ready_write(serving, request));
    let identity = admitted.intent().identity();
    assert_ne!(identity, failed_identity);
    let command =
        worth_store::physical_runtime::PhysicalExecutorCommand::exact_write(admitted, payload)
            .unwrap();
    let outcome = serving.execute_physical_work(command).unwrap();
    assert_eq!(
        outcome.settled().evidence().fate(),
        worth_store::physical_runtime::PhysicalWorkEffectFate::WriteCompleted
    );
    identity
}

pub(crate) fn execute_exact_writeback(
    serving: &ServingPhysicalRuntime,
    _request: PhysicalMutationWorkRequest,
    bytes: Vec<u8>,
) -> worth_store::physical_runtime::PhysicalWorkIdentity {
    let coordinate = worth_store_physical_format::RecordFrameCoordinate::new(
        worth_store_physical_format::RecordArtifactFile::BootstrapCatalog,
        8,
        8,
    )
    .unwrap();
    let residency = serving.certification_physical_residency();
    let lease = residency.pin_exact(coordinate).unwrap();
    let dirty = residency
        .admit_dirty_frame(lease, move |_, target| {
            target.copy_from_slice(&bytes);
        })
        .unwrap();
    let prepared = residency
        .prepare_writeback(
            dirty,
            worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement::BufferedWrite,
        )
        .unwrap();
    let identity = prepared.identity();
    let ready = residency.request_writeback(prepared).unwrap();
    let admitted = residency.admit_writeback(ready).unwrap();
    let outcome = match residency.execute_writeback(admitted).unwrap() {
        worth_store::physical_runtime::PhysicalWritebackExecution::Clean(settlement) => settlement,
        worth_store::physical_runtime::PhysicalWritebackExecution::Retryable(_) => {
            panic!("unfaulted Phase 16 writeback unexpectedly required retry")
        }
        worth_store::physical_runtime::PhysicalWritebackExecution::InspectionRequired(_) => {
            panic!("unfaulted Phase 16 writeback unexpectedly required inspection")
        }
    };
    assert_eq!(
        outcome.effect_fate(),
        worth_store::physical_runtime::PhysicalWorkEffectFate::WriteCompleted
    );
    assert_eq!(
        outcome.recovery(),
        worth_store::physical_runtime::PhysicalWorkRecoveryDisposition::ContinueSettlement
    );
    assert_eq!(residency.counters().dirty_frames(), 0);
    identity
}

pub(crate) fn admit_write(
    serving: &ServingPhysicalRuntime,
    ready: ReadyPhysicalWork,
) -> ResourceAdmittedPhysicalWork {
    serving
        .admit_physical_dispatch(ready, PhysicalDispatchRoute::RecordWrite)
        .unwrap()
}
