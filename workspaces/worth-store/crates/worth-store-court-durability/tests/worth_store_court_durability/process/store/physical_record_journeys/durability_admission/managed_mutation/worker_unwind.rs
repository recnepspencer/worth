use worth_store::physical_runtime::{PhysicalMutationIndeterminateStage, PhysicalMutationPoll};
use worth_store_testkit_store::physical_record_journeys::durability_admission::managed_mutation::*;

#[test]
fn concurrent_worker_unwinds_settle_every_managed_attempt() {
    let parent = tempfile::tempdir().unwrap();
    let (_, placement, _) = configuration();
    let seeds = std::env::var("WORTH_STORE_WORKER_SEEDS")
        .ok()
        .map_or(256, |value| value.parse().expect("positive seed count"));
    for seed in 0_usize..seeds {
        let serving = serving_from_initialization(&parent.path().join(format!("store-{seed}")));
        let gate = serving.certification_pause_physical_mutation_at(
            CertificationPhysicalMutationCheckpoint::BeforeEffectCutover,
        );
        let attempts = 2 + seed % 2;
        let handles: Vec<_> = (0..attempts)
            .map(|offset| {
                let identity = 1 + (seed + offset) % attempts;
                prepare(
                    &serving,
                    placement,
                    [identity as u8; 32],
                    b"unwinding mutation",
                )
                .start()
            })
            .collect();
        assert!(gate.await_arrival());
        gate.certification_release_with_worker_panic();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        for handle in handles {
            while !matches!(handle.poll(), PhysicalMutationPoll::Terminal(_)) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "attempt waiters stayed pending, seed {seed}"
                );
                std::thread::yield_now();
            }
            match handle.wait() {
                PhysicalMutationOutcome::Indeterminate(fate) => {
                    assert_eq!(
                        fate.stage(),
                        PhysicalMutationIndeterminateStage::WorkerPanicked
                    );
                }
                _ => panic!("worker unwinding must leave a terminal failed attempt, seed {seed}"),
            }
        }
        let shutdown = serving.close();
        assert_eq!(shutdown.mutations().started(), attempts as u64);
        assert_eq!(shutdown.mutations().worker_panics(), attempts as u64);
        assert_eq!(shutdown.mutations().indeterminate(), attempts as u64);
        save_panic_trace(seed, shutdown.mutations());
    }
}

fn save_panic_trace(
    seed: usize,
    mutations: worth_store::physical_runtime::PhysicalMutationShutdown,
) {
    let Some(directory) = std::env::var_os("WORTH_STORE_WORKER_ITF_DIR") else {
        return;
    };
    let state = |event, failed| {
        serde_json::json!({
            "event": event, "parked": -1, "handles": -1, "exited": -1,
            "failed": failed, "occupied": -1, "extents": 0, "tails": 0, "growth": 0, "accepted": false,
        })
    };
    let mut states = vec![state("start", 0)];
    states.extend((0..mutations.started()).map(|_| state("dispatch", 0)));
    states.extend((1..=mutations.indeterminate()).map(|failed| state("panic", failed)));
    let trace = serde_json::json!({ "vars": ["event", "parked", "handles", "exited", "failed",
        "occupied", "extents", "tails", "growth", "accepted"], "states": states });
    let path = std::path::PathBuf::from(directory).join(format!("panic_{seed}.itf.json"));
    std::fs::write(path, trace.to_string()).unwrap();
}
