pub use {std::time::Duration, std::time::Instant};

pub use worth_store::physical_runtime::PhysicalWorkCounterStage;

/// Non-terminal stages gauge work that is live now; `Terminal` only counts up.
const LIVE_STAGES: [PhysicalWorkCounterStage; 6] = [
    PhysicalWorkCounterStage::Declared,
    PhysicalWorkCounterStage::Blocked,
    PhysicalWorkCounterStage::Ready,
    PhysicalWorkCounterStage::Queued,
    PhysicalWorkCounterStage::Dispatched,
    PhysicalWorkCounterStage::Settling,
];

/// Waits until no physical work item is live, so terminated or dropped work
/// leaves nothing behind.
pub fn await_live_work_cleanup(serving: &worth_store::physical_runtime::ServingPhysicalRuntime) {
    let deadline =
        worth_execution::MonotonicClock::system().now() + std::time::Duration::from_secs(5);
    loop {
        let counters = serving.physical_work_counters();
        let live = LIVE_STAGES.map(|stage| counters.total(stage));
        if live.iter().all(|count| *count == 0) {
            return;
        }
        if worth_execution::MonotonicClock::system().now() >= deadline {
            let records = serving.physical_work_observer().causal().records();
            let operations = records
                .iter()
                .map(|record| record.backend_operation())
                .collect::<Vec<_>>();
            panic!(
                "physical work stayed live after termination: live={live:?}, terminal={}, settled={}, operations={operations:?}",
                counters.total(PhysicalWorkCounterStage::Terminal),
                records.len(),
            );
        }
        std::thread::yield_now();
    }
}
