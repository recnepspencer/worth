//! Seeded schedules at a live writeback gate. Record gate inputs and channel
//! responses from the Store callers for the Quint protocol replay.
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{json, Value};
use worth_execution::{
    CancellationSource, ExecutionRequest, MapKernelStop, MonotonicTimeController,
    SerialMemoryBudget, SerialRequest, WorkCeilingDenial,
};
use worth_store::physical_runtime::{
    production::PhysicalMutationCheckpoint, PhysicalCommittedBacklogFailure, ServingPhysicalRuntime,
};

use worth_store_application::ApplicationHomeCheckpointOperation;

use super::{publication_stopped, with_backlog, Denial};

const SEEDS: u64 = 256;
const RESULT_LIMIT: Duration = Duration::from_secs(5);

struct Trace(Vec<Value>);

impl Trace {
    fn observe(&mut self, event: &str, actor: u8, outcome: &str) {
        self.0.push(json!({
            "#meta": {"index": self.0.len()}, "event": event, "actor": actor, "outcome": outcome,
        }));
    }

    fn write(self, seed: u64) {
        if let Some(directory) = std::env::var_os("WORTH_STORE_BACKLOG_ITF_DIR") {
            let path =
                std::path::PathBuf::from(directory).join(format!("backlog-{seed:03}.itf.json"));
            let itf = json!({
                "#meta": {"format": "ITF", "description": format!("Store backlog seed {seed}")},
                "vars": ["event", "actor", "outcome"],
                "states": self.0,
            });
            std::fs::write(path, serde_json::to_vec(&itf).unwrap()).unwrap();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Cancellation,
    Deadline,
    PublicationFailure,
    Drain,
}

struct Schedule {
    seed: u64,
    scenario: Scenario,
    contenders: &'static [u8],
    payload_bytes: usize,
    interrupt_first: bool,
}

impl Schedule {
    fn from_seed(seed: u64) -> Self {
        let mixed = (seed + 1)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(23);
        let scenario = match mixed % 4 {
            0 => Scenario::Cancellation,
            1 => Scenario::PublicationFailure,
            2 => Scenario::Deadline,
            _ => Scenario::Drain,
        };
        let contenders = match (mixed & 4 != 0, mixed & 8 != 0) {
            (false, _) => &[1][..],
            (true, false) => &[1, 2][..],
            (true, true) => &[2, 1][..],
        };
        Self {
            seed,
            scenario,
            contenders,
            payload_bytes: (32 + (mixed >> 8) as usize % 16) << 10,
            interrupt_first: mixed & 16 != 0,
        }
    }
}

fn run_seed(seed: u64) {
    let schedule = Schedule::from_seed(seed);
    let directory = tempfile::tempdir().unwrap();
    let policy = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&policy);
    let mut trace = Trace(Vec::new());
    trace.observe("initial", 0, "none");
    with_backlog(
        &directory.path().join("home"),
        &execution,
        schedule.payload_bytes,
        |operation, serving| exercise(schedule, operation, serving, &mut trace),
    );
    trace.write(seed);
}

fn exercise(
    schedule: Schedule,
    operation: &ApplicationHomeCheckpointOperation,
    serving: &ServingPhysicalRuntime,
    trace: &mut Trace,
) {
    let Schedule {
        seed,
        scenario,
        contenders,
        interrupt_first,
        ..
    } = schedule;
    trace.observe("backlog", 0, "due");
    let pause = serving
        .pause_physical_mutation_at(PhysicalMutationCheckpoint::DuringCheckpointFrameWriteback);
    let cancel = CancellationSource::new();
    let time = MonotonicTimeController::new().unwrap();
    let interval = Duration::from_millis(10);
    let deadline =
        (scenario == Scenario::Deadline).then(|| time.clock().deadline_at(time.hold() + interval));
    let caller =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), cancel.token(), deadline);
    let interrupt = || match scenario {
        Scenario::Cancellation => {
            cancel.cancel();
            "cancelled"
        }
        Scenario::Deadline => {
            time.advance(2 * interval).unwrap();
            "deadline"
        }
        _ => unreachable!("this schedule does not interrupt the caller"),
    };
    let (foreground_output, foreground_result) = mpsc::channel();
    let (drain_output, drain_results) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let result =
                operation.automatic_checkpoint_maintenance(&ExecutionRequest::serial(&caller));
            foreground_output.send(observe_caller(result)).unwrap();
        });

        if !pause.await_arrival() {
            pause.release();
            panic!("seed {seed}: upkeep never reached frame writeback");
        }
        trace.observe("writeback", 0, "paused");
        let interrupted = matches!(scenario, Scenario::Cancellation | Scenario::Deadline);
        if interrupted && interrupt_first {
            trace.observe("callerStop", 0, interrupt());
        }
        for &actor in contenders {
            let started = start_drainer(scope, serving, drain_output.clone(), actor);
            if started.recv_timeout(RESULT_LIMIT).is_err() {
                pause.release();
                panic!("seed {seed}: drainer thread never entered");
            }
            trace.observe("contender", actor, "requested");
        }
        let early = if interrupted {
            if !interrupt_first {
                trace.observe("callerStop", 0, interrupt());
            }
            Some(foreground_result.recv_timeout(RESULT_LIMIT))
        } else {
            None
        };
        let premature_drainer = drain_results.try_recv().ok();
        let failed = scenario == Scenario::PublicationFailure;
        if failed {
            serving.certification_fail_next_committed_frame_write();
        }
        if let Some(Ok(outcome)) = early {
            trace.observe("callerReturn", 0, outcome);
        }
        pause.release();
        trace.observe(
            "workerRelease",
            0,
            if failed { "faultArmed" } else { "normal" },
        );

        assert!(
            premature_drainer.is_none(),
            "seed {seed}: a drainer bypassed the occupied publication slot"
        );
        if let Some(result) = early {
            assert_eq!(
                result,
                Ok(if scenario == Scenario::Deadline {
                    "deadline"
                } else {
                    "cancelled"
                }),
                "seed {seed}: caller did not stop during a parked cycle"
            );
        } else {
            let outcome = foreground_result
                .recv_timeout(RESULT_LIMIT)
                .unwrap_or_else(|_| {
                    // Allow the scoped caller to join before failing the court.
                    cancel.cancel();
                    "timedOut"
                });
            trace.observe("callerReturn", 0, outcome);
            assert_eq!(
                outcome,
                if failed {
                    "publicationStopped"
                } else {
                    "drained"
                },
                "seed {seed}"
            );
        }
        observe_drainers(seed, contenders.len(), failed, &drain_results, trace);
        if !failed {
            assert_eq!(
                serving.committed_backlog_bytes(),
                0,
                "seed {seed}: committed chain remained resident"
            );
        }
    });
}

fn start_drainer<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    serving: &'scope ServingPhysicalRuntime,
    results: mpsc::Sender<(u8, &'static str)>,
    actor: u8,
) -> mpsc::Receiver<()> {
    let (starting, started) = mpsc::channel();
    scope.spawn(move || {
        starting.send(()).unwrap();
        let outcome = match serving.publish_committed_backlog() {
            Ok(false) => "empty",
            Ok(true) => "publishedTwice",
            Err(PhysicalCommittedBacklogFailure::PublicationStopped) => "publicationStopped",
            Err(PhysicalCommittedBacklogFailure::WalFlush) => "walFlush",
            Err(PhysicalCommittedBacklogFailure::Shutdown(_)) => "shutdown",
        };
        results.send((actor, outcome)).unwrap();
    });
    started
}

fn observe_caller(
    result: Result<Option<worth_store_application::ApplicationHomeCheckpoint>, Denial>,
) -> &'static str {
    match result {
        Ok(None) => "drained",
        Err(Denial::Execution(WorkCeilingDenial::Stopped(MapKernelStop::Cancelled))) => "cancelled",
        Err(Denial::Execution(WorkCeilingDenial::Stopped(MapKernelStop::DeadlineElapsed))) => {
            "deadline"
        }
        result if publication_stopped(&result) => "publicationStopped",
        _ => "unexpected",
    }
}

fn observe_drainers(
    seed: u64,
    contenders: usize,
    failed: bool,
    results: &mpsc::Receiver<(u8, &'static str)>,
    trace: &mut Trace,
) {
    for _ in 0..contenders {
        let (actor, outcome) = results
            .recv_timeout(RESULT_LIMIT)
            .unwrap_or_else(|error| panic!("seed {seed}: drainer lost its wake: {error}"));
        trace.observe("drainerReturn", actor, outcome);
        assert_eq!(
            outcome,
            if failed {
                "publicationStopped"
            } else {
                "empty"
            },
            "seed {seed}"
        );
    }
}

fn run_shard(shard: u64) {
    if let Ok(selected) = std::env::var("WORTH_STORE_BACKLOG_SEED") {
        let seed: u64 = selected.parse().expect("a reproducible Store backlog seed");
        assert!(seed < SEEDS);
        if seed % 4 == shard {
            run_seed(seed);
        }
        return;
    }
    for seed in (shard..SEEDS).step_by(4) {
        run_seed(seed);
    }
}

#[test]
fn seeded_handoffs_settle_the_first_schedule_shard() {
    run_shard(0);
}

#[test]
fn seeded_handoffs_settle_the_second_schedule_shard() {
    run_shard(1);
}

#[test]
fn seeded_handoffs_settle_the_third_schedule_shard() {
    run_shard(2);
}

#[test]
fn seeded_handoffs_settle_the_fourth_schedule_shard() {
    run_shard(3);
}
