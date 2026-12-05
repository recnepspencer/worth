//! Negative twins of the allocation-free entries: a run on reused cells
//! reports only its own activity, and every control still stops, refuses or
//! contains exactly as a run on fresh cells does.
use worth_execution::{
    CancellationSource, ChargedBytes, ExecutionRequest, ExecutionWorkCeiling, LeaseDenial,
    MapKernelStop, MemoryLimitDenial, MemoryLimitLevel, SerialRequest, WorkCeilingDenial,
};
use worth_foundational::{
    DeterminismContract, ExecutionBudget, ExecutionPhysicalReport, ExecutionPosture,
    ExecutionRequestPolicy,
};

/// An accounted lease-free request with these ceilings.
fn serial(memory: Option<u64>, work: Option<u64>, cancel: &CancellationSource) -> SerialRequest {
    let policy = ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(std::num::NonZeroUsize::MIN, memory, work),
    );
    SerialRequest::from_policy(&policy, cancel.token(), None)
}

fn checkpoint(request: ExecutionRequest<'_, '_>) -> ExecutionPhysicalReport {
    request
        .run_native_with_checkpoint(|context| context.poll())
        .unwrap()
        .1
}

struct Kept(u64);
impl ChargedBytes for Kept {
    fn additional_charged_bytes(&self) -> u64 {
        self.0
    }
}

#[test]
fn a_run_on_reused_cells_reports_only_its_own_physical_activity() {
    let cancel = CancellationSource::new();
    let backing = serial(Some(1 << 20), None, &cancel);
    let request = ExecutionRequest::serial(&backing);
    let own = checkpoint(request);
    let budget = backing.memory().unwrap();
    let mut held = budget.reserve(0).unwrap();
    let measured = request.run_measured_result::<_, Kept>(
        ExecutionWorkCeiling::new(None),
        0,
        &mut held,
        |_, result| {
            result.resize(1 << 16).unwrap();
            Ok(Kept(1 << 12))
        },
    );
    assert!(measured.result.is_ok());
    let peak = measured.report.physical().peak_charged_memory_bytes();
    assert!(peak >= 1 << 16, "the measured run peaked at its own result");
    assert_eq!(checkpoint(request), own, "a held result leaks no activity");
    drop(held);
    assert_eq!(checkpoint(request), own, "a vacated cell starts fresh");
    let panicked = request.run_native_with_checkpoint(|_| -> () { panic!("contained twin") });
    assert_eq!(panicked.map(|_| ()), Err(WorkCeilingDenial::Panicked));
    assert_eq!(checkpoint(request), own, "an unwound run leaks no activity");
    assert_eq!(budget.charged_memory_bytes(), 0, "every hold is released");
}

#[test]
fn cancellation_and_deadline_still_stop_reused_entries() {
    let cancel = CancellationSource::new();
    let backing = serial(Some(1 << 20), Some(1 << 30), &cancel);
    let request = ExecutionRequest::serial(&backing);
    for _ in 0..4 {
        checkpoint(request);
        drop(request.reserve_retained_memory(64).unwrap());
    }
    cancel.cancel();
    let stopped = Err(WorkCeilingDenial::Stopped(MapKernelStop::Cancelled));
    assert_eq!(request.run_native(|_| ()).map(drop), stopped);
    assert_eq!(request.reserve_retained_memory(64).map(drop), stopped);
    assert_eq!(request.consult(), stopped);
    let time = worth_execution::MonotonicTimeController::new().unwrap();
    let expired = backing
        .clone()
        .with_cancellation(CancellationSource::new().token())
        .with_deadline(Some(time.clock().deadline_at(time.hold())));
    let expired = ExecutionRequest::serial(&expired);
    let elapsed = Err(WorkCeilingDenial::Stopped(MapKernelStop::DeadlineElapsed));
    assert_eq!(expired.run_native(|_| ()).map(drop), elapsed);
    assert_eq!(expired.reserve_retained_memory(64).map(drop), elapsed);
    assert_eq!(backing.memory().unwrap().charged_memory_bytes(), 0);
}

#[test]
fn every_reused_top_level_run_gets_its_whole_work_ceiling_again() {
    let cancel = CancellationSource::new();
    let backing = serial(None, Some(5), &cancel);
    let request = ExecutionRequest::serial(&backing);
    for _ in 0..4 {
        let ((), _) = request
            .run_native_with_checkpoint(|context| context.checkpoint(5).unwrap())
            .unwrap();
        let exhausted = request.run_native_with_checkpoint(|context| context.checkpoint(6));
        assert_eq!(
            exhausted.map(|(charged, _)| charged),
            Err(WorkCeilingDenial::Stopped(MapKernelStop::WorkCeiling))
        );
    }
}

fn refused_at(denial: Result<(), WorkCeilingDenial>) -> Option<(u64, MemoryLimitLevel)> {
    match denial {
        Err(WorkCeilingDenial::Admission(LeaseDenial::MemoryExhausted(
            MemoryLimitDenial::Capacity {
                requested, level, ..
            },
        ))) => Some((requested, level)),
        _ => None,
    }
}

#[test]
fn memory_refusal_names_the_same_ledger_on_one_and_two_ledger_lineages() {
    let cancel = CancellationSource::new();
    let backing = serial(Some(1 << 16), None, &cancel);
    let request = ExecutionRequest::serial(&backing);
    let charged = || backing.memory().unwrap().charged_memory_bytes();
    let own = Some((1 << 17, MemoryLimitLevel::Policy { ancestor: 0 }));
    assert_eq!(
        refused_at(request.reserve_retained_memory(1 << 17).map(drop)),
        own
    );
    let held = request.reserve_retained_memory(1000).unwrap();
    assert_eq!(
        charged(),
        1000,
        "an admitted hold charges exactly its bytes"
    );
    drop(held);
    assert_eq!(charged(), 0);
    let unlimited = serial(None, None, &cancel);
    let child = ExecutionRequest::serial(&unlimited);
    let parent = Some((1 << 17, MemoryLimitLevel::Policy { ancestor: 1 }));
    request
        .run_native_with_checkpoint(|_| {
            assert_eq!(
                refused_at(child.reserve_retained_memory(1 << 17).map(drop)),
                parent
            );
            let held = child.reserve_retained_memory(1000).unwrap();
            assert!(charged() >= 1000, "the child's hold draws on its parent");
            drop(held);
        })
        .unwrap();
    assert_eq!(charged(), 0);
    assert_eq!(unlimited.memory().unwrap().charged_memory_bytes(), 0);
}

#[test]
fn a_view_retained_in_a_nested_scope_of_the_same_request_observes_its_cancellation() {
    let cancel = CancellationSource::new();
    let backing = serial(Some(1 << 20), None, &cancel);
    let request = ExecutionRequest::serial(&backing);
    let outcome = request.run_native_with_checkpoint(|_| {
        let (view, _) = request
            .run_native_with_checkpoint(|inner| inner.retain_interruption_view(None).unwrap())
            .unwrap();
        assert_eq!(view.check_live(), Ok(()));
        cancel.cancel();
        assert_eq!(view.check_live(), Err(MapKernelStop::Cancelled));
    });
    assert_eq!(
        outcome.map(drop),
        Err(WorkCeilingDenial::Stopped(MapKernelStop::Cancelled)),
        "the cancelled outer scope ends stopped"
    );
}
