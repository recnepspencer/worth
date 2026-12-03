use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use worth_execution::ExecutionLeaseStatus;
pub mod memory;
pub mod native_allowance;
pub mod source_stage;
pub(crate) use crate::contracts::validation::custom_rule::work_meter::native_rule_debit::CustomPreparationStop;
use crate::contracts::validation::custom_rule::work_meter::native_rule_debit::{
    BorrowedPreparationStops, NativeRuleDebit, PreparationControl,
};
use memory::PreparationMemory;

// Fixed-size ID, BTree node, and wrapper retention for materializing
// structural visits. Borrowed reads and authored checkpoints charge work only;
// variable-size keys and aspect values are claimed separately.
const STRUCTURAL_UNIT_BYTES: u64 = 128;

struct LeasedCustomMeter {
    status: PreparationControl,
    request_stop: std::sync::Mutex<Option<worth_execution::MapKernelStop>>,
    work_ceiling: Option<u64>,
    consumed_work: AtomicU64,
    memory_ceiling: Option<u64>,
    claimed_memory: AtomicU64,
    memory: std::sync::Mutex<Option<PreparationMemory>>,
    stop: std::sync::Mutex<Option<CustomPreparationStop>>,
    planning: PlanningCounters,
}

/// The unbounded rule counters every planning visit and plan item charges
/// through. Their values are never read: without a maximum the count cannot
/// exhaust, and a stop also records the leased first stop, after which every
/// safe point of this budget refuses. Sharing them is therefore unobservable
/// and spares two allocations per visit or item.
struct PlanningCounters {
    consumed: Arc<AtomicU64>,
    exhausted: Arc<AtomicBool>,
}

// The leased meter's Arc, its shared planning counter pair and one evaluating
// work meter's counter pair coexist. ArcInner layouts include padding.
fn meter_metadata_bytes() -> u64 {
    let counter_pair = std::mem::size_of::<(usize, usize, AtomicU64)>()
        + std::mem::size_of::<(usize, usize, AtomicBool)>();
    (std::mem::size_of::<(usize, usize, LeasedCustomMeter)>() + 2 * counter_pair) as u64
}

#[derive(Clone)]
pub struct CustomPreparationBudget(Arc<LeasedCustomMeter>);

impl CustomPreparationBudget {
    pub(crate) fn new(
        status: ExecutionLeaseStatus,
        work_ceiling: Option<u64>,
        memory_ceiling: Option<u64>,
    ) -> Self {
        Self::with_control(
            PreparationControl::Lease(status),
            work_ceiling,
            memory_ceiling,
        )
    }
    fn with_control(
        status: PreparationControl,
        work_ceiling: Option<u64>,
        memory_ceiling: Option<u64>,
    ) -> Self {
        Self(Arc::new(LeasedCustomMeter {
            status,
            request_stop: std::sync::Mutex::new(None),
            work_ceiling,
            consumed_work: AtomicU64::new(0),
            memory_ceiling,
            claimed_memory: AtomicU64::new(0),
            memory: std::sync::Mutex::new(None),
            stop: std::sync::Mutex::new(None),
            planning: PlanningCounters {
                consumed: Arc::new(AtomicU64::new(0)),
                exhausted: Arc::new(AtomicBool::new(false)),
            },
        }))
    }

    pub(crate) fn tracked(
        lease: &worth_execution::ExecutionResourceLease<'_>,
    ) -> Result<Self, worth_execution::MemoryLimitDenial> {
        let base = meter_metadata_bytes();
        let payer = lease.reserve_memory(base)?;
        let budget = Self::new(lease.status(), lease.policy().work_ceiling(), None);
        *budget
            .0
            .memory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(PreparationMemory::Owned { payer, base });
        Ok(budget)
    }

    pub(crate) fn packet_tracked(
        status: ExecutionLeaseStatus,
        work_ceiling: Option<u64>,
        payer: crate::contracts::execution::packet_memory::scratch::SharedPacketScratch,
    ) -> Result<Self, worth_execution::MemoryLimitDenial> {
        let metadata = meter_metadata_bytes();
        let base = payer.reserve_structural_base(metadata)?;
        let budget = Self::new(status, work_ceiling, None);
        *budget
            .0
            .memory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(PreparationMemory::Packet { payer, base });
        Ok(budget)
    }

    pub(crate) fn charged_work(&self) -> u64 {
        self.0.consumed_work.load(Ordering::Relaxed)
    }

    pub(crate) fn claimed_memory(&self) -> u64 {
        self.0.claimed_memory.load(Ordering::Relaxed)
    }

    pub(crate) fn stop(&self) -> Option<CustomPreparationStop> {
        *self
            .0
            .stop
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn deny_unchecked(&self) {
        let mut stop = self
            .0
            .stop
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        stop.get_or_insert(CustomPreparationStop::UncheckedCustomKernel);
    }

    /// Candidate-local inspection is request work, not a rule's allowance.
    pub(crate) fn try_visit(&self, units: usize) -> bool {
        self.planning_meter()
            .try_charge_work(u64::try_from(units).unwrap_or(u64::MAX))
    }

    pub(crate) fn try_plan_item(&self, retained_bytes: u64) -> bool {
        let meter = self.planning_meter();
        meter.try_charge_work(1) && meter.try_claim_bytes(retained_bytes)
    }

    fn planning_meter(&self) -> CustomInvariantWorkMeter {
        CustomInvariantWorkMeter {
            maximum: None,
            consumed: Arc::clone(&self.0.planning.consumed),
            exhausted: Arc::clone(&self.0.planning.exhausted),
            leased: Some(Arc::clone(&self.0)),
        }
    }
}

#[derive(Clone)]
pub struct CustomInvariantWorkMeter {
    maximum: Option<NonZeroU64>,
    consumed: Arc<AtomicU64>,
    exhausted: Arc<AtomicBool>,
    leased: Option<Arc<LeasedCustomMeter>>,
}

impl CustomInvariantWorkMeter {
    pub fn new(maximum: Option<NonZeroU64>) -> Self {
        Self {
            maximum,
            consumed: Arc::new(AtomicU64::new(0)),
            exhausted: Arc::new(AtomicBool::new(false)),
            leased: None,
        }
    }

    pub fn with_lease(mut self, budget: &CustomPreparationBudget) -> Self {
        self.leased = Some(Arc::clone(&budget.0));
        self
    }

    pub(crate) fn for_evaluation(&self, budget: &CustomPreparationBudget) -> Self {
        let Some(maximum) = self.maximum else {
            return Self::new(None).with_lease(budget);
        };
        let remaining = maximum
            .get()
            .saturating_sub(self.consumed.load(Ordering::Relaxed));
        let Some(remaining) = NonZeroU64::new(remaining) else {
            let meter = Self::new(Some(maximum)).with_lease(budget);
            meter.stop(CustomPreparationStop::WorkExhausted);
            return meter;
        };
        Self::new(Some(remaining)).with_lease(budget)
    }

    fn stop(&self, reason: CustomPreparationStop) {
        self.native_debit().stop(reason);
    }

    pub(crate) fn leased_stop(&self) -> Option<CustomPreparationStop> {
        self.native_debit().leased_stop()
    }

    fn safe_point(&self) -> bool {
        self.native_debit().safe_point()
    }

    pub(crate) fn native_debit(&self) -> NativeRuleDebit<'_> {
        NativeRuleDebit::borrow(
            self.maximum,
            &self.consumed,
            &self.exhausted,
            self.leased.as_ref().map(|meter| BorrowedPreparationStops {
                control: &meter.status,
                first_stop: &meter.stop,
                request_stop: &meter.request_stop,
            }),
        )
    }

    pub(crate) fn try_charge(&self, units: usize) -> bool {
        if self.exceeded() || !self.safe_point() {
            return false;
        }
        let Ok(units) = u64::try_from(units) else {
            self.stop(CustomPreparationStop::WorkExhausted);
            return false;
        };
        if !self.try_claim_bytes(units.saturating_mul(STRUCTURAL_UNIT_BYTES)) {
            return false;
        }
        self.try_charge_work(units)
    }

    // Read-only planning visits have work but no allocation. Every retained
    // plan payload is claimed explicitly by try_plan_item's byte declaration.
    pub(super) fn try_charge_work(&self, units: u64) -> bool {
        if let Some(leased) = &self.leased
            && let PreparationControl::Stage(loan) = &leased.status
        {
            if !self.try_debit_native_work(units) {
                return false;
            }
            return match loan.checkpoint(units) {
                Ok(()) => true,
                Err(cause) => {
                    self.loan_failed(cause);
                    false
                }
            };
        }
        if self.exceeded() || !self.safe_point() {
            return false;
        }
        if let Some(leased) = &self.leased
            && {
                let update_counter = &leased.consumed_work;
                let mut current = update_counter.load(Ordering::Relaxed);
                loop {
                    let Some(updated_value) = current
                        .checked_add(units)
                        .filter(|next| leased.work_ceiling.is_none_or(|ceiling| *next <= ceiling))
                    else {
                        break Err(current);
                    };
                    match update_counter.compare_exchange_weak(
                        current,
                        updated_value,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    ) {
                        Ok(previous) => break Ok(previous),
                        Err(reloaded_value) => current = reloaded_value,
                    }
                }
            }
            .is_err()
        {
            self.stop(CustomPreparationStop::WorkExhausted);
            return false;
        }
        if {
            let update_counter = &self.consumed;
            let mut current = update_counter.load(Ordering::Relaxed);
            loop {
                let Some(updated_value) = current
                    .checked_add(units)
                    .filter(|next| self.maximum.is_none_or(|maximum| *next <= maximum.get()))
                else {
                    break Err(current);
                };
                match update_counter.compare_exchange_weak(
                    current,
                    updated_value,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(previous) => break Ok(previous),
                    Err(reloaded_value) => current = reloaded_value,
                }
            }
        }
        .is_err()
        {
            self.stop(CustomPreparationStop::WorkExhausted);
            return false;
        }
        true
    }
    /// Exact charged units; diagnostic provenance keeps its nonzero minimum.
    pub(crate) fn charged_work(&self) -> u64 {
        self.consumed.load(Ordering::Relaxed)
    }

    pub(crate) fn consumed(&self) -> NonZeroU64 {
        NonZeroU64::new(self.charged_work().max(1)).unwrap(/* Proof: max(1) guarantees a positive u64 before NonZeroU64 construction. */ )
    }
    pub(crate) fn exceeded(&self) -> bool {
        self.exhausted.load(Ordering::Relaxed)
    }
    pub(crate) fn mark_exceeded(&self) {
        self.exhausted.store(true, Ordering::Relaxed);
    }
}

impl crate::validation::custom_rule::registration::CustomInvariantLeaseBudget
    for CustomInvariantWorkMeter
{
    fn checkpoint(&self, units: u64) -> bool {
        self.try_charge_work(units)
    }

    fn claim_result(&self, bytes: u64) -> bool {
        self.try_claim_bytes(bytes)
    }

    fn claim_scratch(&self, bytes: u64) -> bool {
        self.try_claim_bytes(bytes)
    }

    fn check_scratch_peak(&self, bytes: u64) -> bool {
        self.check_claim_peak(bytes)
    }
}

#[cfg(test)]
pub mod allocation_tests;
