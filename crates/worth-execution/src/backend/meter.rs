use std::{
    cell::RefCell,
    marker::PhantomData,
    rc::Rc,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
};

use crate::{
    authority::{ExecutionResourceLease, SerialMemoryBudget},
    report::ChargedBytes,
};

thread_local! {
    static ACTIVE_METER: RefCell<Vec<Rc<RefCell<KernelState>>>> = const { RefCell::new(Vec::new()) };
}

mod request_observation;
pub(crate) use request_observation::{
    active_cancelled, active_deadline, active_nested_stop_owner, active_serial_memory,
};

pub(crate) fn active_stop() -> Option<KernelStop> {
    ACTIVE_METER.with(|active| {
        let active = active.borrow();
        let mut meter = active.last()?.borrow_mut();
        let KernelState {
            limits,
            nested_stop,
            ..
        } = &mut *meter;
        limits
            .safe_point(nested_stop)
            .err()
            .or(meter.checkpoint_stop)
    })
}

mod activity;
use activity::KernelMeterGuard;
mod cancellation_lineage;
mod kernel_state_pool;
mod observation_scope;
pub(crate) use observation_scope::ObservationScope;
mod memory_observation;
pub(crate) use memory_observation::{active_serial_memory_lineage, available_serial_memory_bytes};
mod detached;
pub(crate) use detached::detach_meter_for_test;
mod checkpoint;
mod work_loan;
pub use work_loan::{ExecutionWorkLoan, ExecutionWorkLoanDenial};
mod kernel_receipt;
pub use kernel_receipt::{ExecutionKernelReceipt, ExecutionKernelReceiptStorage};
mod framework_bytes;
mod interruption_view;
mod invoking_scope;
pub(crate) use invoking_scope::{run_invoking_preparation, run_invoking_scope};
mod nested;
mod nested_stop;
mod single_stage;
pub(crate) use single_stage::joined_stage;
mod prepared_context;
mod run_context;
mod structural_span;
pub(crate) use activity::{enter_certification_activity, enter_retained_memory, has_active_kernel};
pub(crate) use nested::{record_nested, record_nested_outcome};
pub use nested_stop::NestedComputationStop;
use nested_stop::NestedStop;
pub(crate) use nested_stop::NestedStopOwner;
pub(crate) use nested_stop::{request_refusal, request_stop};
pub(crate) use prepared_context::PreparedMeterContext;
pub(crate) use structural_span::StructuralSpanFailure;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelStop {
    Cancelled,
    DeadlineElapsed,
    WorkCounterOverflow,
    WorkCeiling,
    NestedStopped,
    /// An explicitly accounted API was used without an accounted scope.
    AccountingUnavailable,
}

impl KernelStop {
    pub(crate) fn work_counter_overflow() -> Self {
        request_stop(Self::WorkCounterOverflow)
    }
}

impl ChargedBytes for KernelStop {
    fn additional_charged_bytes(&self) -> u64 {
        0
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum KernelFailure<E> {
    Stop(KernelStop),
    Domain(E),
    Panic,
    ResultCapacityExceeded,
}

impl<E> From<KernelStop> for KernelFailure<E> {
    fn from(value: KernelStop) -> Self {
        Self::Stop(value)
    }
}

#[derive(Clone)]
pub(crate) struct RunLimits {
    work_loan_affinity: Option<Arc<work_loan::WorkLoanAffinity>>,
    cancellation: cancellation_lineage::CancellationLineage,
    deadline: Option<crate::MonotonicDeadline>,
    ceiling: Option<u64>,
    ceiling_owner: NestedStopOwner,
    worker_activity: Arc<WorkerActivity>,
    physical_activity: Arc<PhysicalActivity>,
    physical_cell_charged: bool,
    force_serial: bool,
    bound_to_lease: bool,
    /// The memory limit a lease-free run takes from its policy, inherited by
    /// every lease-free descendant.
    serial_memory: Option<SerialMemoryBudget>,
    accounted: bool,
}

#[derive(Default)]
struct WorkerActivity {
    current: AtomicUsize,
    peak: AtomicUsize,
}

#[derive(Debug, Default)]
struct PhysicalActivity {
    current_memory: AtomicU64,
    peak_memory: AtomicU64,
    discarded_work: AtomicU64,
}

#[derive(Debug)]
pub(crate) struct MemoryActivityGuard(Arc<PhysicalActivity>, u64);

impl MemoryActivityGuard {
    pub(crate) fn resize(&mut self, bytes: u64) -> Result<(), crate::MemoryLimitDenial> {
        if bytes >= self.1 {
            let added = bytes - self.1;
            let previous = {
                let mut held = self.0.current_memory.load(Ordering::Acquire);
                loop {
                    let Some(updated_value) = held.checked_add(added) else {
                        break Err(held);
                    };
                    match self.0.current_memory.compare_exchange_weak(
                        held,
                        updated_value,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    ) {
                        Ok(previous) => break Ok(previous),
                        Err(reloaded_value) => held = reloaded_value,
                    }
                }
            }
            .map_err(|charged| {
                crate::MemoryLimitDenial::overflow(added, charged, crate::MemoryLimitLevel::Process)
            })?;
            self.0
                .peak_memory
                .fetch_max(previous + added, Ordering::AcqRel);
        } else {
            self.0
                .current_memory
                .fetch_sub(self.1 - bytes, Ordering::AcqRel);
        }
        self.1 = bytes;
        Ok(())
    }
}

impl Drop for MemoryActivityGuard {
    fn drop(&mut self) {
        self.0.current_memory.fetch_sub(self.1, Ordering::AcqRel);
    }
}

pub(crate) struct WorkerActivityGuard(Arc<WorkerActivity>);

impl Drop for WorkerActivityGuard {
    fn drop(&mut self) {
        self.0.current.fetch_sub(1, Ordering::AcqRel);
    }
}

impl RunLimits {
    pub(crate) fn poll_request(&self) -> Result<(), KernelStop> {
        self.safe_point(&mut NestedStop::Clear)
    }
    pub(crate) fn work_stop_owner(&self) -> NestedStopOwner {
        self.ceiling_owner
    }
    pub(crate) fn has_parent() -> bool {
        ACTIVE_METER.with(|active| !active.borrow().is_empty())
    }

    pub(crate) fn has_leased_parent() -> bool {
        ACTIVE_METER.with(|active| {
            active
                .borrow()
                .last()
                .is_some_and(|parent| parent.borrow().limits.bound_to_lease)
        })
    }

    fn safe_point(&self, stop: &mut NestedStop) -> Result<(), KernelStop> {
        if self.cancellation.is_cancelled() {
            stop.record(NestedStopOwner::Request);
            return Err(KernelStop::Cancelled);
        }
        if self
            .deadline
            .as_ref()
            .is_some_and(|deadline| deadline.is_elapsed())
        {
            stop.record(NestedStopOwner::Request);
            return Err(KernelStop::DeadlineElapsed);
        }
        Ok(())
    }

    pub(crate) fn ceiling(&self) -> Option<u64> {
        self.ceiling
    }

    pub(crate) fn force_serial(&self) -> bool {
        self.force_serial
    }

    pub(crate) fn serial_memory(&self) -> Option<&SerialMemoryBudget> {
        self.serial_memory.as_ref()
    }

    pub(crate) fn enter_physical_worker(&self, newly_active: bool) -> Option<WorkerActivityGuard> {
        if !newly_active {
            return None;
        }
        let active = self.worker_activity.current.fetch_add(1, Ordering::AcqRel) + 1;
        self.worker_activity
            .peak
            .fetch_max(active, Ordering::AcqRel);
        Some(WorkerActivityGuard(Arc::clone(&self.worker_activity)))
    }

    pub(crate) fn worker_high_watermark(&self) -> usize {
        self.worker_activity.peak.load(Ordering::Acquire)
    }

    pub(crate) fn enter_memory(&self, bytes: u64) -> MemoryActivityGuard {
        let current = self
            .physical_activity
            .current_memory
            .fetch_add(bytes, Ordering::AcqRel)
            + bytes;
        self.physical_activity
            .peak_memory
            .fetch_max(current, Ordering::AcqRel);
        MemoryActivityGuard(Arc::clone(&self.physical_activity), bytes)
    }

    pub(crate) fn peak_memory(&self) -> u64 {
        self.physical_activity.peak_memory.load(Ordering::Acquire)
    }

    pub(crate) fn add_discarded_work(&self, units: u64) {
        self.physical_activity
            .discarded_work
            .fetch_add(units, Ordering::AcqRel);
    }

    pub(crate) fn discarded_work(&self) -> u64 {
        self.physical_activity
            .discarded_work
            .load(Ordering::Acquire)
    }
}

struct KernelMeter {
    capture: Option<kernel_receipt::Capture>,
    work: u64,
    span: u64,
}

struct KernelState {
    issued_work_loan: Option<Arc<work_loan::WorkLoanAffinity>>,
    limits: RunLimits,
    accounting: Option<KernelMeter>,
    nested_stop: NestedStop,
    pending_request_refusal: bool,
    checkpoint_stop: Option<KernelStop>,
}

impl KernelState {
    fn work(&self) -> u64 {
        self.accounting.as_ref().map_or(0, |meter| meter.work)
    }
    fn capture_mut(&mut self) -> Option<&mut kernel_receipt::Capture> {
        self.accounting.as_mut()?.capture.as_mut()
    }
    fn take_capture(&mut self) -> Option<kernel_receipt::Capture> {
        self.accounting.as_mut()?.capture.take()
    }
    fn set_capture(&mut self, capture: Option<kernel_receipt::Capture>) {
        self.accounting
            .as_mut()
            .expect("receipt requires accounted execution")
            .capture = capture;
    }
}

/// Worker-local checkpoint and cost context. Its fields are private so a
/// kernel cannot claim uncharged work or widen inherited limits.
pub struct KernelContext<'a, 'lease> {
    meter: Rc<RefCell<KernelState>>,
    _lease: PhantomData<&'a ExecutionResourceLease<'lease>>,
}

impl<'a, 'lease> KernelContext<'a, 'lease> {
    pub(crate) fn safe_point(&self) -> Result<(), KernelStop> {
        let mut meter = self.meter.borrow_mut();
        let KernelState {
            limits,
            nested_stop,
            ..
        } = &mut *meter;
        limits.safe_point(nested_stop)
    }
    pub(crate) fn new(limits: RunLimits) -> Self {
        crate::backend::setup_observation::stage_setup();
        Self {
            meter: kernel_state_pool::acquire(KernelState {
                issued_work_loan: None,
                accounting: limits.accounted.then(|| KernelMeter {
                    capture: None,
                    work: 0,
                    span: 0,
                }),
                limits,
                nested_stop: NestedStop::Clear,
                pending_request_refusal: false,
                checkpoint_stop: None,
            }),
            _lease: PhantomData,
        }
    }

    pub(crate) fn enter(&self) -> KernelMeterGuard {
        ACTIVE_METER.with(|active| active.borrow_mut().push(Rc::clone(&self.meter)));
        KernelMeterGuard
    }

    pub(crate) fn cost(&self) -> (u64, u64) {
        let meter = self.meter.borrow();
        meter
            .accounting
            .as_ref()
            .map_or((0, 0), |meter| (meter.work, meter.span))
    }

    pub fn has_accounting(&self) -> bool {
        self.meter.borrow().accounting.is_some()
    }

    pub(crate) fn nested_stopped(&self) -> bool {
        self.meter.borrow().nested_stop.owner().is_some()
    }

    pub(crate) fn checkpoint_stop(&self) -> Option<KernelStop> {
        self.meter.borrow().checkpoint_stop
    }
}

// The owned observation guard lends, but cannot replace, the active meter.
pub(super) fn visit_active_meter_for_test(
    mut visit: impl FnMut(Option<&mut KernelContext<'_, '_>>),
) {
    let meter = ACTIVE_METER.with(|stack| stack.borrow().last().cloned());
    match meter {
        Some(meter) => {
            let mut context = KernelContext {
                meter,
                _lease: PhantomData,
            };
            visit(Some(&mut context));
        }
        None => visit(None),
    }
}
