//! Original-request close admission and retained one-head progression.
use super::{RuntimeWorldCloseDenial as Denial, RuntimeWorldCloseReport, RuntimeWorldCloseState};
use crate::lifecycle::owner::RuntimeWorldOwnerState;
use worth_execution::{
    drain_cooperative_retirement, try_lock_retirement, CooperativeRetirementLockDenial,
    CooperativeStep, ExecutionRequest,
};

#[derive(Debug, Default)]
pub(in crate::lifecycle) struct CloseProgress {
    pub(super) home: super::home_owner_progress::HomeOwnerRetirementProgress,
    pub(super) pending_recovered: Option<super::recovered::RecoveredCloseRetirement>,
    pub(super) retired_recovered: Vec<super::recovered::RecoveredCloseRetirement>,
    pub(super) recovered_position: usize,
    _retired_recovered_funding: Option<worth_execution::ExecutionMemoryReservation>,
    pending: Option<crate::branch::registry::PendingProductHeadClose>,
    released_heads: usize,
    report: Option<RuntimeWorldCloseReport>,
    recovered: Vec<super::RuntimeWorldRecoveredCustodyReport>,
    recovered_funding: Option<worth_execution::ExecutionMemoryReservation>,
    component_custody: super::component_custody::HandedBackCustody,
    _metadata_funding: Option<worth_execution::ExecutionMemoryReservation>,
}

impl CloseProgress {
    pub(super) fn prepare_task(
        request: &ExecutionRequest<'_, '_>,
        recovery: &crate::recovery::RecoveryCatalog,
        history: &crate::history::CompositeHistoryCatalog,
        component_custody: super::component_custody::HandedBackCustody,
    ) -> Result<std::sync::Arc<std::sync::Mutex<Self>>, Denial> {
        let (layout, _) = std::alloc::Layout::new::<[std::sync::atomic::AtomicUsize; 2]>()
            .extend(std::alloc::Layout::new::<std::sync::Mutex<Self>>())
            .expect("fixed World close task layout fits");
        let funding = request
            .reserve_retained_memory(layout.pad_to_align().size() as u64)
            .map_err(Denial::Execution)?;
        let (recovered, recovered_funding) = recovery.prepare_close_reports(request)?;
        let (retired_recovered, retired_recovered_funding) =
            super::recovered::prepare(request, recovered.len())?;
        Ok(std::sync::Arc::new(std::sync::Mutex::new(Self {
            home: super::home_owner_progress::HomeOwnerRetirementProgress::prepare(
                request, history,
            )?,
            pending_recovered: None,
            retired_recovered,
            recovered_position: 0,
            _retired_recovered_funding: retired_recovered_funding,
            pending: None,
            released_heads: 0,
            report: None,
            recovered,
            recovered_funding,
            component_custody,
            _metadata_funding: funding,
        })))
    }

    /// Recheck, under the final gates, everything prepared outside them.
    pub(super) fn validate_prepared(
        &self,
        recovery: &crate::recovery::RecoveryCatalog,
        history: &crate::history::CompositeHistoryCatalog,
        custody: &crate::branch::OwnerCreatedComponentCustodyRegistry,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        self.home.validate(history)?;
        self.component_custody.validate(custody)?;
        recovery.validate_close_reports(&self.recovered, request)
    }
}

pub(super) fn close_owner<D, I, E, Ctx, T>(
    state: &RuntimeWorldOwnerState<D, I, E, Ctx, T>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<RuntimeWorldCloseReport, Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    let phase = state.close.try_lock().map_err(|_| Denial::Busy)?.state();
    if phase == RuntimeWorldCloseState::Closed {
        return Err(Denial::AlreadyClosed);
    }
    if !state
        .owner_present
        .load(std::sync::atomic::Ordering::Acquire)
    {
        return Err(Denial::OwnerUnavailable);
    }
    if phase == RuntimeWorldCloseState::Open {
        admit(state, request)?;
    }
    let close = state.close.try_lock().map_err(|_| Denial::Busy)?;
    if close.state() == RuntimeWorldCloseState::Closed {
        return Err(Denial::AlreadyClosed);
    }
    let task = close
        .progress
        .as_ref()
        .cloned()
        .ok_or(Denial::CloseProgressInvariant)?;
    drop(close);
    // Root permanently owns this SAME task. Try-only exclusive driving never
    // lends it out, restores it, or drops its last Arc on a budgeted return.
    // The guard spans only World-local nonwaiting metadata steps below, never
    // Native/Signal/provider calls, I/O, or live capability destruction.
    let mut progress = try_lock_retirement(&task).map_err(retirement_lock_denial)?;
    drain_heads(state, request, &mut progress)?;
    let mut report = finish_report(&state.close, &mut progress)?;
    report.retain_close_task(task.clone());
    Ok(report)
}

fn drain_heads<D, I, E, Ctx, T>(
    state: &RuntimeWorldOwnerState<D, I, E, Ctx, T>,
    request: &ExecutionRequest<'_, '_>,
    progress: &mut CloseProgress,
) -> Result<(), Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    drain_cooperative_retirement(
        request,
        |request| {
            if progress.report.is_some() {
                return Ok(CooperativeStep::Complete(()));
            }
            request.check_live().map_err(Denial::Stopped)?;
            if progress.pending.is_none() {
                progress.pending = state
                    .branches
                    .try_take_next_for_close()
                    .map_err(|_| Denial::Busy)?;
            }
            if let Some(pending) = progress.pending.as_mut() {
                // The actual entry is already retained before either owner phase.
                request.check_live().map_err(Denial::Stopped)?;
                pending.advance(&state.history, request)?;
                progress.released_heads += 1;
                drop(progress.pending.take());
                return Ok(CooperativeStep::Continue);
            }
            state
                .recovery
                .validate_close_reports(&progress.recovered, request)?;
            state.recovery.cancel_uninstalled_for_close(request)?;
            progress.component_custody.drain(&state.custody)?;
            progress.report = Some(RuntimeWorldCloseReport::new(
                Vec::new(),
                std::mem::take(&mut progress.recovered),
                progress.recovered_funding.take(),
                super::report::RuntimeWorldCloseReleaseCounts {
                    released_product_head_pins: progress.released_heads,
                    retired_owner_created_custody: progress.component_custody.work().len(),
                    ..Default::default()
                },
                state.retention.active_observation_count(),
                std::mem::take(&mut progress.component_custody),
            ));
            Ok(CooperativeStep::Complete(()))
        },
        || Denial::Busy,
        Denial::Execution,
    )
}

fn retirement_lock_denial(cause: CooperativeRetirementLockDenial) -> Denial {
    match cause {
        CooperativeRetirementLockDenial::Busy => Denial::Busy,
        CooperativeRetirementLockDenial::Poisoned => Denial::CloseProgressPoisoned,
    }
}

fn finish_report(
    contract: &std::sync::Mutex<super::RuntimeWorldCloseContract>,
    progress: &mut CloseProgress,
) -> Result<RuntimeWorldCloseReport, Denial> {
    // Once the terminal report exists, preserve it even if this metadata lock
    // is busy. A late stop does not erase already completed owner retirement.
    let mut close = try_lock_retirement(contract).map_err(retirement_lock_denial)?;
    if progress.report.is_none() {
        return Err(Denial::CloseProgressInvariant);
    }
    close.finish()?;
    let report = progress.report.take().expect("original close report");
    drop(close);
    Ok(report)
}

fn admit<D, I, E, Ctx, T>(
    state: &RuntimeWorldOwnerState<D, I, E, Ctx, T>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    super::admission::prepare(state, request)?.begin();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn owner() -> (
        crate::branch::reference_test_fixture::RealReferenceFixture,
        crate::lifecycle::RuntimeWorldOwnerRoot<(), (), (), (), ()>,
    ) {
        let mut fixture = crate::branch::reference_test_fixture::real_fixture(8, 8);
        let owner = crate::lifecycle::RuntimeWorldOwnerRoot::new(fixture.owner_inputs(
            crate::budget::RuntimeWorldBudgets::without_policy_limits(),
            crate::lifecycle::RuntimeWorldClock::new(std::sync::Arc::new(
                worth_execution::time::TimeSampler::new(std::sync::Arc::new(
                    worth_execution::time::ControlledTime::at_unix_secs(0),
                )),
            )),
        ))
        .unwrap();
        (fixture, owner)
    }
    #[test]
    fn close_finish_busy_retains_same_root_task_and_original_report() {
        let (_fixture, owner) = owner();
        let cancel = worth_execution::CancellationSource::new();
        let policy =
            crate::test_execution_policy::serial_request().with_cancellation(cancel.token());
        let request = ExecutionRequest::serial(&policy);
        admit(&owner.state, &request).unwrap();
        let task = owner
            .state
            .close
            .lock()
            .unwrap()
            .progress
            .as_ref()
            .unwrap()
            .clone();
        let mut progress = task.try_lock().unwrap();
        drain_heads(&owner.state, &request, &mut progress).unwrap();
        let report = progress.report.as_ref().unwrap() as *const RuntimeWorldCloseReport;
        let close = owner.state.close.lock().unwrap();
        assert!(std::sync::Arc::ptr_eq(
            close.progress.as_ref().unwrap(),
            &task
        ));
        assert_eq!(
            finish_report(&owner.state.close, &mut progress).unwrap_err(),
            Denial::Busy
        );
        assert_eq!(progress.report.as_ref().unwrap() as *const _, report);
        drop(progress);
        // A normal Busy return from close itself has no restoration lock or
        // lost task: the lifecycle guard is deliberately still held here.
        assert_eq!(
            close_owner(&owner.state, &request).unwrap_err(),
            Denial::Busy
        );
        drop(close);
        cancel.cancel();
        let report = close_owner(&owner.state, &request).unwrap();
        assert_eq!(report.released_product_head_pins(), 0);
        assert_eq!(
            owner.lifecycle_observation(),
            crate::lifecycle::RuntimeWorldOwnerLifecycleObservation::Closed
        );
    }
    #[test]
    fn close_poison_retains_actual_task_and_never_restores_serving() {
        let (_fixture, owner) = owner();
        let policy = crate::test_execution_policy::serial_request();
        let request = ExecutionRequest::serial(&policy);
        admit(&owner.state, &request).unwrap();
        let task = owner
            .state
            .close
            .lock()
            .unwrap()
            .progress
            .as_ref()
            .unwrap()
            .clone();
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _drive = task.try_lock().unwrap();
            panic!("actual close task unwind");
        }));
        assert!(panic.is_err());
        assert_eq!(
            close_owner(&owner.state, &request).unwrap_err(),
            Denial::CloseProgressPoisoned
        );
        let close = owner.state.close.lock().unwrap();
        assert_eq!(close.state(), RuntimeWorldCloseState::Closing);
        assert!(std::sync::Arc::ptr_eq(
            close.progress.as_ref().unwrap(),
            &task
        ));
    }
    #[test]
    fn borrowed_preclose_guard_excludes_calls_and_drop_preserves_open() {
        let (fixture, owner) = owner();
        assert!(matches!(
            owner.bootstrap_root(fixture.bootstrap_intent()),
            crate::branch::RuntimeWorldBootstrapOutcome::Performed(_)
        ));
        let policy = crate::test_execution_policy::serial_request();
        let request = ExecutionRequest::serial(&policy);
        assert!(owner.try_admit_call().is_some());
        let admission = owner.try_prepare_close_admission(&request).unwrap();
        assert!(owner.try_admit_call().is_none());
        assert!(matches!(
            close_owner(&owner.state, &request),
            Err(Denial::Busy)
        ));
        drop(admission);
        assert_eq!(
            owner.lifecycle_observation(),
            crate::lifecycle::RuntimeWorldOwnerLifecycleObservation::Open
        );
        assert!(owner.try_admit_call().is_some());
        assert!(owner.state.bootstrap.try_lock().is_ok());
        assert!(owner.state.operation.state.try_lock().is_ok());
        assert!(owner.state.close.try_lock().is_ok());
        assert!(owner.close(&request).unwrap().retained_records().is_empty());
    }
    #[test]
    fn preclose_begin_ignores_late_stop_and_retains_the_same_close_task() {
        let (_fixture, owner) = owner();
        let cancel = worth_execution::CancellationSource::new();
        let policy =
            crate::test_execution_policy::serial_request().with_cancellation(cancel.token());
        let request = ExecutionRequest::serial(&policy);
        let admission = owner.try_prepare_close_admission(&request).unwrap();
        let task = admission.task.clone();
        cancel.cancel();
        admission.begin();
        assert_eq!(
            owner.lifecycle_observation(),
            crate::lifecycle::RuntimeWorldOwnerLifecycleObservation::Closing
        );
        assert!(std::sync::Arc::ptr_eq(
            owner.state.close.lock().unwrap().progress.as_ref().unwrap(),
            &task
        ));
        assert!(matches!(owner.close(&request), Err(Denial::Stopped(_))));
        let retry = crate::test_execution_policy::serial_request();
        assert!(owner
            .close(&ExecutionRequest::serial(&retry))
            .unwrap()
            .retained_records()
            .is_empty());
    }
    #[test]
    fn active_recovery_and_request_stop_refuse_without_sealing() {
        let (fixture, owner) = owner();
        assert!(matches!(
            owner.bootstrap_root(fixture.bootstrap_intent()),
            crate::branch::RuntimeWorldBootstrapOutcome::Performed(_)
        ));
        let policy = crate::test_execution_policy::serial_request();
        let request = ExecutionRequest::serial(&policy);
        let active = owner.try_admit_call().unwrap();
        assert!(matches!(
            owner.try_prepare_close_admission(&request),
            Err(Denial::InFlightCriticalSection)
        ));
        drop(active);
        let recovery = owner
            .reserve_recovery_operation_if_open_and_bootstrapped()
            .unwrap();
        assert!(matches!(
            owner.try_prepare_close_admission(&request),
            Err(Denial::InFlightCriticalSection)
        ));
        drop(recovery);
        let cancel = worth_execution::CancellationSource::new();
        cancel.cancel();
        let stopped = policy.with_cancellation(cancel.token());
        assert!(matches!(
            owner.try_prepare_close_admission(&ExecutionRequest::serial(&stopped)),
            Err(Denial::Stopped(_))
        ));
        assert_eq!(
            owner.lifecycle_observation(),
            crate::lifecycle::RuntimeWorldOwnerLifecycleObservation::Open
        );
    }
}
