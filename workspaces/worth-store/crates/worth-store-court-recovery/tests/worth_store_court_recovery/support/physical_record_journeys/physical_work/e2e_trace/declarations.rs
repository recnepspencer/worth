pub(crate) use tempfile::tempdir;
pub(crate) use worth_foundational::FoundationalPerformanceWorkClass;
pub(crate) use worth_proof::TransitionOutcome;
pub(crate) use {
    worth_store::physical_runtime::FilesystemMediaAdmission,
    worth_store::physical_runtime::PhysicalDispatchDenial,
    worth_store::physical_runtime::PhysicalDispatchRoute,
    worth_store::physical_runtime::PhysicalExecutorCommand,
    worth_store::physical_runtime::PhysicalRecordOpen,
    worth_store::physical_runtime::PhysicalRuntimeAdmission,
    worth_store::physical_runtime::PhysicalStore,
    worth_store::physical_runtime::PhysicalWorkCapacity,
    worth_store::physical_runtime::PhysicalWorkCounterStage,
    worth_store::physical_runtime::PhysicalWorkEffectFate,
    worth_store::physical_runtime::PhysicalWorkOperationFamily,
    worth_store::physical_runtime::PhysicalWorkPressureClass,
    worth_store::physical_runtime::PhysicalWorkRecoveryDisposition,
};
pub(crate) use {
    worth_store_physical_backend::FilesystemAccessPosture,
    worth_store_physical_backend::MediaFaultDirective,
    worth_store_physical_backend::MediaOperationRole,
};

pub(crate) use {
    crate::physical_record_journeys::physical_work::fixture::io_pressure::disjoint_io_pressure_fixture,
    worth_store_testkit_store::physical_record_journeys::physical_work::dispatch::ready_read_work,
    worth_store_testkit_store::physical_record_journeys::physical_work::executor::admitted_write,
    worth_store_testkit_store::physical_record_journeys::physical_work::fixture::runtime::serving_from_initialization_with_work_profile,
};

pub(crate) fn assert_causal_trace(
    causal: &[worth_store::physical_runtime::PhysicalWorkCausalRecord],
) {
    assert_eq!(causal.len(), 4);
    let mut terminal_totals = causal
        .iter()
        .map(|record| {
            assert!(record.backend_operation().is_some());
            match record.effect_fate() {
                worth_store::physical_runtime::PhysicalWorkEffectFate::ReadCompleted => {
                    assert_eq!(record.recovery(), worth_store::physical_runtime::PhysicalWorkRecoveryDisposition::NoEffect);
                }
                worth_store::physical_runtime::PhysicalWorkEffectFate::WriteCompleted => {
                    assert_eq!(
                        record.recovery(),
                        worth_store::physical_runtime::PhysicalWorkRecoveryDisposition::ContinueSettlement
                    );
                }
                fate => panic!("joined trace observed an unexpected effect fate: {fate:?}"),
            }
            record.counters().total(worth_store::physical_runtime::PhysicalWorkCounterStage::Terminal)
        })
        .collect::<Vec<_>>();
    terminal_totals.sort_unstable();
    assert_eq!(terminal_totals, [2, 3, 4, 5]);
    for (index, record) in causal.iter().enumerate() {
        for other in &causal[index + 1..] {
            assert_ne!(record.identity(), other.identity());
            assert_ne!(record.backend_operation(), other.backend_operation());
            assert_ne!(record.ticket(), other.ticket());
        }
    }
}

/// Offers ready read work on the record-write route: dispatch refuses it
/// before any backend effect and releases the ready work.
pub(crate) fn assert_dispatch_route_refusal(
    serving: &worth_store::physical_runtime::ServingPhysicalRuntime,
    ready: worth_store::physical_runtime::ReadyPhysicalWork,
) {
    assert!(matches!(
        serving.admit_physical_dispatch(ready, PhysicalDispatchRoute::RecordWrite),
        Err(PhysicalDispatchDenial::RouteMismatch {
            operation: PhysicalWorkOperationFamily::ArtifactRangeRead,
            route: PhysicalDispatchRoute::RecordWrite,
        })
    ));
}

pub(crate) fn assert_queued_mix(
    counters: worth_store::physical_runtime::PhysicalWorkCounterSnapshot,
) {
    assert_eq!(
        counters.total(worth_store::physical_runtime::PhysicalWorkCounterStage::Queued),
        4
    );
    assert_eq!(
        counters.total(worth_store::physical_runtime::PhysicalWorkCounterStage::Terminal),
        1
    );
    assert_eq!(
        counters.count_under_pressure(
            worth_store::physical_runtime::PhysicalWorkOperationFamily::ArtifactRangeRead,
            worth_store::physical_runtime::PhysicalWorkPressureClass::ForegroundInternalRead,
            worth_store::physical_runtime::PhysicalWorkCounterStage::Queued,
        ),
        2
    );
    assert_eq!(
        counters.count_under_pressure(
            worth_store::physical_runtime::PhysicalWorkOperationFamily::ArtifactRangeWrite,
            worth_store::physical_runtime::PhysicalWorkPressureClass::ForegroundMutation,
            worth_store::physical_runtime::PhysicalWorkCounterStage::Queued,
        ),
        2
    );
}

pub(crate) fn wait_until(mut predicate: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !predicate() && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(
        predicate(),
        "trace did not reach its bounded observation point"
    );
}
