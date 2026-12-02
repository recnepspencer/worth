//! Reused mutation workers: warm sequential mutations create no thread, a
//! running mutation never delays another, at most the parked bound stays
//! alive, and stopping releases every parked worker.
#![expect(
    clippy::disallowed_methods,
    reason = "category: managed-mutation worker unit-test harness; purpose: drive MutationWorkerPool exactly as PhysicalMutationRuntimeOwner::start does; source: worth_store::physical_runtime::durability::lifecycle::managed_work::worker_pool_tests; lexical counts: std::thread::spawn=0, std::thread::scope=4, std::thread::Scope::spawn=1; channels and scope joins coordinate every worker"
)]
use std::sync::mpsc;
use std::sync::Arc;

use super::worker_pool::{
    MutationDispatch, MutationJob, MutationWorkerPool, MAXIMUM_PARKED_WORKERS,
};

/// Starts `job` the way the owner does; returns whether a thread was created.
fn start<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    pool: &Arc<MutationWorkerPool>,
    workers: &mut Vec<std::thread::ScopedJoinHandle<'scope, ()>>,
    job: MutationJob,
) -> bool {
    match pool.dispatch(job) {
        MutationDispatch::Parked => false,
        MutationDispatch::NeedsWorker(job) => {
            let pool = Arc::clone(pool);
            workers.push(scope.spawn(move || pool.work(job)));
            true
        }
    }
}

fn wait_parked(pool: &MutationWorkerPool, parked: usize) {
    while pool.parked() != parked {
        std::thread::yield_now();
    }
}

#[test]
fn warm_sequential_mutations_run_on_one_reused_worker() {
    let pool = Arc::new(MutationWorkerPool::default());
    let (done, finished) = mpsc::channel();
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        let mut created = 0;
        for index in 0..50 {
            let done = done.clone();
            created += usize::from(start(
                scope,
                &pool,
                &mut workers,
                Box::new(move || done.send(index).unwrap()),
            ));
            assert_eq!(finished.recv().unwrap(), index);
            wait_parked(&pool, 1);
        }
        assert_eq!(created, 1, "only the first mutation creates a worker");
        pool.stop();
    });
    assert_eq!(pool.parked(), 0, "stopping joined the parked worker");
}

#[test]
fn a_running_mutation_never_delays_another() {
    let pool = Arc::new(MutationWorkerPool::default());
    let (release, blocked) = mpsc::channel::<()>();
    let (done, finished) = mpsc::channel();
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        let first_done = done.clone();
        assert!(start(
            scope,
            &pool,
            &mut workers,
            Box::new(move || {
                blocked.recv().unwrap();
                first_done.send("first").unwrap();
            }),
        ));
        assert!(
            start(
                scope,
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
        pool.stop();
    });
}

#[test]
fn workers_beyond_the_parked_bound_exit() {
    let pool = Arc::new(MutationWorkerPool::default());
    let running = MAXIMUM_PARKED_WORKERS + 2;
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Arc::new(std::sync::Mutex::new(blocked));
    let (entered, all_entered) = mpsc::channel();
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for _ in 0..running {
            let blocked = Arc::clone(&blocked);
            let entered = entered.clone();
            assert!(start(
                scope,
                &pool,
                &mut workers,
                Box::new(move || {
                    entered.send(()).unwrap();
                    blocked.lock().unwrap().recv().unwrap();
                }),
            ));
        }
        (0..running).for_each(|_| all_entered.recv().unwrap());
        (0..running).for_each(|_| release.send(()).unwrap());
        while workers.iter().filter(|worker| worker.is_finished()).count() != 2 {
            std::thread::yield_now();
        }
        wait_parked(&pool, MAXIMUM_PARKED_WORKERS);
        pool.stop();
    });
    assert_eq!(pool.parked(), 0);
}

#[test]
fn a_panicking_mutation_retires_its_worker() {
    let pool = Arc::new(MutationWorkerPool::default());
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        assert!(start(
            scope,
            &pool,
            &mut workers,
            Box::new(|| panic!("mutation panicked")),
        ));
        while !workers[0].is_finished() {
            std::thread::yield_now();
        }
        assert_eq!(pool.parked(), 0, "a panicked worker is never reused");
        let (done, finished) = mpsc::channel();
        assert!(start(
            scope,
            &pool,
            &mut workers,
            Box::new(move || done.send(()).unwrap())
        ));
        finished.recv().unwrap();
        pool.stop();
    });
}
