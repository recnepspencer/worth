//! Reused mutation workers: warm sequential mutations create no thread, a
//! running mutation never delays another, at most the parked bound stays
//! alive, and stopping releases every parked worker.
#![expect(
    clippy::disallowed_methods,
    reason = "category: managed-mutation worker unit-test harness; purpose: drive MutationWorkerPool exactly as PhysicalMutationRuntimeOwner::start does; source: worth_store::physical_runtime::durability::lifecycle::managed_work::worker_pool_tests; lexical count: thread-builder=1; channels and joins coordinate every worker"
)]
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc};

use super::worker_pool::{MutationDispatch, MutationJob, MutationWorker, MutationWorkerPool};

fn start(
    pool: &Arc<MutationWorkerPool>,
    workers: &mut Vec<MutationWorker>,
    job: MutationJob,
) -> bool {
    match pool.dispatch(workers, job) {
        MutationDispatch::Parked => false,
        MutationDispatch::NeedsWorker(job) => {
            let pool = Arc::clone(pool);
            let exited = Arc::new(AtomicBool::new(false));
            let worker_exit = Arc::clone(&exited);
            let handle = std::thread::Builder::new()
                .spawn(move || pool.work(job, worker_exit))
                .unwrap();
            workers.push(MutationWorker::new(handle, exited));
            true
        }
    }
}

fn stop(pool: &MutationWorkerPool, workers: Vec<MutationWorker>) {
    pool.stop();
    workers.into_iter().for_each(MutationWorker::join);
}

fn wait_parked(pool: &MutationWorkerPool, parked: usize) {
    while pool.parked() != parked {
        std::thread::yield_now();
    }
}

#[test]
fn warm_sequential_mutations_run_on_one_reused_worker() {
    let pool = Arc::new(MutationWorkerPool::new(2));
    let (done, finished) = mpsc::channel();
    let mut workers = Vec::new();
    let mut created = 0;
    for index in 0..50 {
        let done = done.clone();
        created += usize::from(start(
            &pool,
            &mut workers,
            Box::new(move || done.send(index).unwrap()),
        ));
        assert_eq!(finished.recv().unwrap(), index);
        wait_parked(&pool, 1);
    }
    assert_eq!(created, 1, "only the first mutation creates a worker");
    stop(&pool, workers);
    assert_eq!(pool.parked(), 0, "stopping joined the parked worker");
}

#[test]
fn a_running_mutation_never_delays_another() {
    let pool = Arc::new(MutationWorkerPool::new(2));
    let (release, blocked) = mpsc::channel::<()>();
    let (done, finished) = mpsc::channel();
    let mut workers = Vec::new();
    let first_done = done.clone();
    assert!(start(
        &pool,
        &mut workers,
        Box::new(move || {
            blocked.recv().unwrap();
            first_done.send("first").unwrap();
        }),
    ));
    assert!(
        start(
            &pool,
            &mut workers,
            Box::new(move || done.send("second").unwrap())
        ),
        "no worker is free, so the second gets its own"
    );
    assert_eq!(finished.recv().unwrap(), "second", "while the first runs");
    release.send(()).unwrap();
    assert_eq!(finished.recv().unwrap(), "first");
    wait_parked(&pool, 2);
    stop(&pool, workers);
}

#[test]
fn parked_dispatch_joins_every_worker_that_exited_after_a_spike() {
    let seeds = std::env::var("WORTH_STORE_WORKER_SEEDS")
        .ok()
        .map_or(256, |value| value.parse().expect("positive seed count"));
    for seed in 0_u64..seeds {
        let pool = Arc::new(MutationWorkerPool::new(2));
        let mut workers = Vec::new();
        let mut blocked = Vec::new();
        let mut trace = vec![pool_state("start", &pool, &workers)];
        let (entered, all_entered) = mpsc::channel();
        for index in 0..4 {
            let (release, wait) = mpsc::channel();
            let entered = entered.clone();
            assert!(start(
                &pool,
                &mut workers,
                Box::new(move || {
                    entered.send(index).unwrap();
                    wait.recv().unwrap();
                })
            ));
            blocked.push(release);
            trace.push(pool_state("dispatch", &pool, &workers));
        }
        for _ in 0..4 {
            all_entered.recv().unwrap();
        }
        // Keep every other worker in flight while selecting the next completion.
        let mut order = [0, 1, 2, 3];
        let mut choice = seed;
        for remaining in (2..=4).rev() {
            order.swap(remaining - 1, choice as usize % remaining);
            choice /= remaining as u64;
        }
        for (completed, index) in order.into_iter().enumerate() {
            blocked[index].send(()).unwrap();
            let completed = completed + 1;
            let parked = completed.min(2);
            wait_parked(&pool, parked);
            while workers.iter().filter(|worker| worker.has_exited()).count() != completed - parked
            {
                std::thread::yield_now();
            }
            trace.push(pool_state("complete", &pool, &workers));
        }

        let (done, finished) = mpsc::channel();
        assert!(!start(
            &pool,
            &mut workers,
            Box::new(move || done.send(()).unwrap())
        ));
        finished.recv().unwrap();
        wait_parked(&pool, 2);
        assert_eq!(
            workers.len(),
            2,
            "parked dispatch must close every exited handle, seed {seed}"
        );
        trace.push(pool_state("warm", &pool, &workers));
        stop(&pool, workers);
        assert_eq!(pool.parked(), 0);
        save_trace(&format!("pool_{seed}"), trace);
    }
}

fn pool_state(event: &str, pool: &MutationWorkerPool, workers: &[MutationWorker]) -> String {
    let parked = pool.parked();
    let handles = workers.len();
    let exited = workers.iter().filter(|worker| worker.has_exited()).count();
    format!(
        r#"{{"event":"{event}","parked":{parked},"handles":{handles},"exited":{exited},"failed":0,"occupied":-1,"extents":0,"tails":0,"growth":0,"accepted":false}}"#
    )
}

fn save_trace(name: &str, states: Vec<String>) {
    if let Some(directory) = std::env::var_os("WORTH_STORE_WORKER_ITF_DIR") {
        let states = states.join(",");
        let trace = format!(
            r#"{{"vars":["event","parked","handles","exited","failed","occupied","extents","tails","growth","accepted"],"states":[{states}]}}"#
        );
        let path = std::path::PathBuf::from(directory).join(format!("{name}.itf.json"));
        std::fs::write(path, trace).unwrap();
    }
}

#[test]
fn a_panicking_mutation_retires_its_worker() {
    let pool = Arc::new(MutationWorkerPool::new(2));
    let mut workers = Vec::new();
    assert!(start(
        &pool,
        &mut workers,
        Box::new(|| panic!("mutation panicked")),
    ));
    while !workers[0].has_exited() {
        std::thread::yield_now();
    }
    assert_eq!(pool.parked(), 0, "a panicked worker is never reused");
    let (done, finished) = mpsc::channel();
    assert!(start(
        &pool,
        &mut workers,
        Box::new(move || done.send(()).unwrap())
    ));
    finished.recv().unwrap();
    stop(&pool, workers);
}
