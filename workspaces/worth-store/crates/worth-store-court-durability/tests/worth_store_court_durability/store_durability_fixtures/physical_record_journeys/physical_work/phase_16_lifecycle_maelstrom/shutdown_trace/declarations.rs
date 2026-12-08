pub(crate) use {std::time::Duration, std::time::Instant};

pub(crate) use worth_store_physical_backend::MediaPauseGate;
pub(crate) use {
    worth_store::physical_runtime::CertificationFrameReadFailure,
    worth_store::physical_runtime::CertificationFrameWorkFailure,
    worth_store::physical_runtime::PhysicalExecutorCommand,
    worth_store::physical_runtime::PhysicalResidencyCertification,
    worth_store::physical_runtime::PhysicalStoreCloseOutcome,
    worth_store::physical_runtime::PhysicalStoreClosePhase,
    worth_store::physical_runtime::PhysicalStoreClosePlan,
    worth_store::physical_runtime::PhysicalWorkEffectFate,
    worth_store::physical_runtime::PhysicalWorkExecution,
    worth_store::physical_runtime::PhysicalWorkExecutionOutcome,
    worth_store::physical_runtime::PhysicalWorkIdentity,
    worth_store::physical_runtime::PhysicalWorkPreEffectDenial,
    worth_store::physical_runtime::ServingPhysicalRuntime,
};
pub(crate) use {
    worth_store_physical_format::RecordArtifactFile,
    worth_store_physical_format::RecordFrameCoordinate,
};

pub(crate) use {crate::store_durability_fixtures::physical_record_journeys::physical_work::phase_16_lifecycle_maelstrom::joined_execution::JoinedTrace, crate::store_durability_fixtures::physical_record_journeys::physical_work::phase_16_lifecycle_maelstrom::world::MaelstromWorld, crate::store_durability_fixtures::physical_work::phase_16_lifecycle_maelstrom::LifecycleMaelstromModel};

pub(crate) fn close_and_finish(
    world: MaelstromWorld,
    trace: JoinedTrace,
    model: &LifecycleMaelstromModel,
) {
    let fresh = crate::store_durability_fixtures::physical_record_journeys::physical_work::phase_16_lifecycle_maelstrom::fresh_process::spawn(&world.root);
    let close_read = crate::store_durability_fixtures::physical_record_journeys::physical_work::phase_16_lifecycle_maelstrom::workflows::ready_read(&world.serving, world.fixture.reads[0].clone());
    let close_read = crate::store_durability_fixtures::physical_record_journeys::physical_work::phase_16_lifecycle_maelstrom::workflows::admit_read(&world.serving, close_read);
    let close_read_identity = close_read.intent().identity();
    let close_read =
        worth_store::physical_runtime::PhysicalExecutorCommand::read(close_read).unwrap();
    let close_execution = world.serving.physical_work_execution();
    let hot_pin = prewarmed_writeback_pin(&world.serving);
    let abandoned = crate::store_durability_fixtures::physical_record_journeys::physical_work::phase_16_lifecycle_maelstrom::workflows::ready_read(&world.serving, world.fixture.reads[0].clone());
    let abandoned_identity = abandoned.intent().identity();
    drop(abandoned);
    world.gates.close_read_activation.arm().unwrap();
    let (plan, close_read) = drain_dispatched_read(
        world.serving,
        close_execution,
        close_read,
        &world.gates.close_read,
    );
    let closed = execute_fenced_close(plan, hot_pin);
    assert!(world.gates.close_read_activation.is_consumed());
    assert_eq!(
        close_read.settled().evidence().fate(),
        worth_store::physical_runtime::PhysicalWorkEffectFate::ReadCompleted
    );
    assert!(matches!(
        closed,
        worth_store::physical_runtime::PhysicalStoreCloseOutcome::Closed { .. }
    ));
    assert_shutdown(&closed, &trace, abandoned_identity, close_read_identity);
    let fresh = fresh.open_after_close();
    assert_ne!(fresh.process.get(), std::process::id());
    assert_eq!(fresh.root_generation, model.fresh_root_generation);
    let mut actual_records = fresh.records;
    actual_records.sort();
    let mut expected_records = model
        .fresh_records
        .iter()
        .map(|record| record.to_vec())
        .collect::<Vec<_>>();
    expected_records.sort();
    assert_eq!(actual_records, expected_records);
}

pub(crate) struct HotPinFence {
    pub(crate) residency: PhysicalResidencyCertification,
    pub(crate) coordinate: RecordFrameCoordinate,
}

pub(crate) fn prewarmed_writeback_pin(
    serving: &worth_store::physical_runtime::ServingPhysicalRuntime,
) -> HotPinFence {
    let residency = serving.certification_physical_residency();
    let coordinate = worth_store_physical_format::RecordFrameCoordinate::new(
        worth_store_physical_format::RecordArtifactFile::BootstrapCatalog,
        8,
        8,
    )
    .unwrap();
    let hot = residency.pin_exact(coordinate).unwrap();
    assert_eq!(hot.physical_work_count(), 0);
    drop(hot);
    HotPinFence {
        residency,
        coordinate,
    }
}

fn drain_dispatched_read(
    serving: ServingPhysicalRuntime,
    execution: PhysicalWorkExecution,
    command: PhysicalExecutorCommand,
    media_gate: &MediaPauseGate,
) -> (PhysicalStoreClosePlan, PhysicalWorkExecutionOutcome) {
    use worth_store::physical_runtime::{
        PhysicalMutationIdempotencyIssuanceDenial, PhysicalMutationIdempotencyMaterial,
        ShutdownFenceDenial,
    };

    let submission = serving.record_submission();
    std::thread::scope(|scope| {
        let effect = scope.spawn(move || execution.execute_physical_work(command));
        if !wait_until(|| media_gate.reached_context().is_some()) {
            media_gate.release();
            panic!("the admitted read never reached its backend gate");
        }
        let gated_operation = media_gate
            .reached_context()
            .and_then(|context| context.operation());
        let closing = scope.spawn(move || serving.close_plan());
        let fenced = wait_until(|| {
            matches!(
                submission
                    .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new([0xf0; 32])),
                Err(PhysicalMutationIdempotencyIssuanceDenial::Shutdown(
                    ShutdownFenceDenial::ShuttingDown
                ))
            )
        });
        // The serving fence drains the admitted read before handing media
        // custody to the termination director.
        let drain_pending = !closing.is_finished();
        media_gate.release();
        assert!(fenced, "close must fence new serving calls");
        assert!(
            drain_pending,
            "close must drain the paused read before taking media"
        );
        let plan = closing.join().unwrap();
        let effect = effect.join().unwrap().unwrap();
        assert_eq!(
            effect
                .settled()
                .effect_identity()
                .expect("dispatched close read must retain its backend identity")
                .backend_operation(),
            gated_operation.expect("dispatched close gate must bind an identified operation")
        );
        (plan, effect)
    })
}

fn execute_fenced_close(
    plan: PhysicalStoreClosePlan,
    hot_pin: HotPinFence,
) -> PhysicalStoreCloseOutcome {
    let progress = plan.observation();
    let admission_stopped = plan.certification_pause_at(PhysicalStoreClosePhase::AdmissionStopped);
    let closing = std::thread::spawn(move || plan.execute());
    let reached = admission_stopped.await_arrival();
    let pin = hot_pin.residency.pin_exact(hot_pin.coordinate);
    let settlement_complete = progress.reached(PhysicalStoreClosePhase::DispatchSettlementComplete);
    let media_released = progress.reached(PhysicalStoreClosePhase::MediaReleased);
    admission_stopped.release();
    let closed = closing.join().unwrap();
    assert!(reached, "shutdown must stop instance admission");
    assert!(matches!(
        pin,
        Err(CertificationFrameReadFailure::PhysicalWork(
            CertificationFrameWorkFailure::PreEffect(PhysicalWorkPreEffectDenial::AdmissionStopped)
        ))
    ));
    assert!(!settlement_complete);
    assert!(!media_released);
    closed
}

pub(crate) fn assert_shutdown(
    closed: &PhysicalStoreCloseOutcome,
    trace: &JoinedTrace,
    abandoned: worth_store::physical_runtime::PhysicalWorkIdentity,
    dispatched_close: PhysicalWorkIdentity,
) {
    let drain = closed.shutdown().work().drain();
    assert!(drain
        .continued_after_consumer_cancellation()
        .contains(&trace.post_dispatch_cancellation));
    assert!(drain
        .cancelled_before_dispatch()
        .contains(&trace.pre_dispatch_cancellation));
    assert!(drain.released_before_dispatch().contains(&trace.denial));
    assert!(drain.released_before_dispatch().contains(&abandoned));
    assert!(drain.settled().contains(&dispatched_close));
    assert_eq!(closed.shutdown().work().residual(), 0);
}

fn wait_until(mut predicate: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !predicate() && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    predicate()
}
