use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use worth_execution::{CancellationSource, CancellationToken, MonotonicClock};

use super::super::{
    AdmissibleWork, ArtifactAccess, ArtifactId, ExecutorRefusal, IoLane, IoPermitGate,
    IoPermitGateLimits, PhysicalExecutor,
};

fn limits(total: usize, background: usize) -> IoPermitGateLimits {
    IoPermitGateLimits::new(
        NonZeroUsize::new(total).unwrap(),
        NonZeroUsize::new(background).unwrap(),
    )
}

fn await_waiters(gate: &IoPermitGate, foreground: usize, background: usize) {
    while {
        let observed = gate.observe();
        observed.waiting_foreground != foreground || observed.waiting_background != background
    } {
        std::thread::yield_now();
    }
}

fn spin() {
    for _ in 0..200 {
        std::hint::spin_loop();
    }
}

/// With foreground callers queued, a waiting background caller is granted
/// after exactly three foreground grants, then foreground resumes.
#[test]
fn a_waiting_background_caller_is_granted_after_three_foreground_grants() {
    let gate = IoPermitGate::new(limits(1, 1));
    let token = CancellationToken::new();
    let held = gate
        .acquire(&AdmissibleWork::new(IoLane::ForegroundRead, &token))
        .unwrap();
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut threads = Vec::new();
    for lane in [IoLane::ForegroundCommit; 4] {
        let (gate, order) = (gate.clone(), Arc::clone(&order));
        threads.push(std::thread::spawn(move || {
            let token = CancellationToken::new();
            let permit = gate.acquire(&AdmissibleWork::new(lane, &token)).unwrap();
            order.lock().unwrap().push('F');
            drop(permit);
        }));
    }
    await_waiters(&gate, 4, 0);
    let (background_gate, background_order) = (gate.clone(), Arc::clone(&order));
    threads.push(std::thread::spawn(move || {
        let token = CancellationToken::new();
        let work = AdmissibleWork::new(IoLane::BackgroundMaintenance, &token);
        let permit = background_gate.acquire(&work).unwrap();
        background_order.lock().unwrap().push('B');
        drop(permit);
    }));
    await_waiters(&gate, 4, 1);
    drop(held);
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(*order.lock().unwrap(), ['F', 'F', 'F', 'B', 'F']);
}

#[test]
fn a_waiter_is_refused_before_effects_only_for_cancellation_deadline_or_shutdown() {
    let gate = IoPermitGate::new(limits(1, 1));
    let token = CancellationToken::new();
    let held = gate
        .acquire(&AdmissibleWork::new(IoLane::ForegroundRead, &token))
        .unwrap();

    let source = CancellationSource::new();
    let cancelled = source.token();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(5));
        source.cancel();
    });
    let refused = gate.acquire(&AdmissibleWork::new(IoLane::ForegroundRead, &cancelled));
    assert_eq!(refused.err(), Some(ExecutorRefusal::Cancelled));
    canceller.join().unwrap();

    let clock = MonotonicClock::system();
    let deadline = clock.deadline_at(clock.now() + Duration::from_millis(5));
    let work = AdmissibleWork::new(IoLane::BackgroundMaintenance, &token).with_deadline(&deadline);
    assert_eq!(
        gate.acquire(&work).err(),
        Some(ExecutorRefusal::DeadlineExpired)
    );

    let waiter = {
        let gate = gate.clone();
        std::thread::spawn(move || {
            let token = CancellationToken::new();
            gate.acquire(&AdmissibleWork::new(IoLane::ForegroundCommit, &token))
                .err()
        })
    };
    await_waiters(&gate, 1, 0);
    gate.begin_shutdown();
    assert_eq!(waiter.join().unwrap(), Some(ExecutorRefusal::ShuttingDown));
    let observed = gate.observe();
    assert_eq!(
        (observed.waiting_foreground, observed.waiting_background),
        (0, 0)
    );
    drop(held);
    gate.await_quiescent();
}

/// Committed settlement is granted at once while every permit is held and
/// callers of both lanes queue, and after shutdown began.
#[test]
fn committed_settlement_bypasses_a_saturated_and_shutting_down_gate() {
    let executor = Arc::new(PhysicalExecutor::new(limits(2, 1)));
    let token = CancellationToken::new();
    let commit = AdmissibleWork::new(IoLane::ForegroundCommit, &token);
    let wal = [(ArtifactId::new(1), ArtifactAccess::Shared)];
    let settlement = executor
        .admit_effect(&commit, &wal)
        .unwrap()
        .cross_commit_point();
    let held = [
        executor.gate().acquire(&commit).unwrap(),
        executor.gate().acquire(&commit).unwrap(),
    ];
    let queued: Vec<_> = [IoLane::ForegroundRead, IoLane::BackgroundMaintenance]
        .into_iter()
        .map(|lane| {
            let executor = Arc::clone(&executor);
            std::thread::spawn(move || {
                let token = CancellationToken::new();
                executor
                    .gate()
                    .acquire(&AdmissibleWork::new(lane, &token))
                    .err()
            })
        })
        .collect();
    await_waiters(executor.gate(), 1, 1);
    executor.begin_shutdown();

    let (sent, received) = mpsc::channel();
    let settling = Arc::clone(&executor);
    std::thread::spawn(move || {
        let synced = settling.gate().acquire_settlement_priority(&settlement);
        let retired = settling.gate().acquire_settlement_priority(&settlement);
        let active = settling.gate().observe().active;
        drop((synced, retired));
        settlement.complete();
        sent.send(active).unwrap();
    });
    let active = received
        .recv_timeout(Duration::from_secs(10))
        .expect("settlement never waits on the saturated gate");
    assert_eq!(active, 4, "two settlements beside the two held permits");
    for refused in queued {
        assert_eq!(refused.join().unwrap(), Some(ExecutorRefusal::ShuttingDown));
    }
    drop(held);
    executor.await_quiescent();
    assert_eq!(executor.gate().observe().settlement_grants, 2);
}

/// Eight background and four foreground threads saturate a gate with two
/// permits, one of which background may hold. Every commit crosses its
/// point and completes settlement; no caller is refused; background keeps
/// making progress throughout.
#[test]
fn committed_settlement_completes_under_saturation_while_background_progresses() {
    const COMMITS_PER_THREAD: u64 = 200;
    let executor = Arc::new(PhysicalExecutor::new(limits(2, 1)));
    let settled = Arc::new(AtomicU64::new(0));
    let background_ops = Arc::new(AtomicU64::new(0));
    let foreground_done = Arc::new(AtomicBool::new(false));

    let background: Vec<_> = (0..8_u64)
        .map(|index| {
            let (executor, ops, done) = (
                Arc::clone(&executor),
                Arc::clone(&background_ops),
                Arc::clone(&foreground_done),
            );
            std::thread::spawn(move || {
                let work = AdmissibleWork::shutdown_bound(IoLane::BackgroundMaintenance);
                let arena = [(ArtifactId::new(100 + index), ArtifactAccess::Shared)];
                while !done.load(Ordering::Acquire) {
                    let read = executor
                        .admit_effect(&work, &arena)
                        .expect("background waits; it is never refused");
                    spin();
                    drop(read);
                    ops.fetch_add(1, Ordering::Relaxed);
                }
            })
        })
        .collect();
    let foreground: Vec<_> = (0..4_u64)
        .map(|index| {
            let (executor, settled) = (Arc::clone(&executor), Arc::clone(&settled));
            std::thread::spawn(move || {
                let work = AdmissibleWork::shutdown_bound(IoLane::ForegroundCommit);
                let wal = [(ArtifactId::new(index), ArtifactAccess::Shared)];
                for _ in 0..COMMITS_PER_THREAD {
                    let barrier = executor
                        .admit_effect(&work, &wal)
                        .expect("foreground waits; it is never refused");
                    spin();
                    let settlement = barrier.cross_commit_point();
                    let settling = executor.gate().acquire_settlement_priority(&settlement);
                    drop(settling);
                    settlement.complete();
                    settled.fetch_add(1, Ordering::Relaxed);
                }
            })
        })
        .collect();
    for thread in foreground {
        thread.join().unwrap();
    }
    let background_during_foreground = background_ops.load(Ordering::Relaxed);
    foreground_done.store(true, Ordering::Release);
    for thread in background {
        thread.join().unwrap();
    }
    assert_eq!(settled.load(Ordering::Relaxed), 4 * COMMITS_PER_THREAD);
    let observed = executor.gate().observe();
    assert_eq!(observed.settlement_grants, 4 * COMMITS_PER_THREAD);
    assert_eq!(observed.foreground_grants, 4 * COMMITS_PER_THREAD);
    // Background is owed a turn after every three foreground grants it
    // waits through, so it advances at least a quarter as often.
    assert!(
        background_during_foreground >= COMMITS_PER_THREAD,
        "background progressed {background_during_foreground} times"
    );
}

/// The release that empties a shutting-down gate wakes a quiescence wait at
/// once, whichever holder it is: a permit, a settlement or a scope.
#[test]
fn the_last_release_wakes_a_quiescence_wait() {
    let executor = Arc::new(PhysicalExecutor::new(limits(2, 1)));
    let work = AdmissibleWork::shutdown_bound(IoLane::ForegroundCommit);
    let settlement = executor
        .admit_effect(&work, &[])
        .unwrap()
        .cross_commit_point();
    let permit = executor.gate().acquire(&work).unwrap();
    let settling = executor.gate().acquire_settlement_priority(&settlement);
    let (entered, scope_held) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let maintenance = {
        let executor = Arc::clone(&executor);
        std::thread::spawn(move || {
            let work = AdmissibleWork::shutdown_bound(IoLane::BackgroundMaintenance);
            executor.run_maintenance(work, super::super::MaintenanceBudget::unbounded(), |_| {
                entered.send(()).unwrap();
                released.recv().unwrap();
            })
        })
    };
    scope_held.recv().unwrap();
    executor.begin_shutdown();
    let (quiet, quiescent) = mpsc::channel();
    let waiter = {
        let executor = Arc::clone(&executor);
        std::thread::spawn(move || {
            executor.await_quiescent();
            quiet.send(()).unwrap();
        })
    };
    drop(permit);
    drop(settling);
    settlement.complete();
    assert!(quiescent.recv_timeout(Duration::from_millis(50)).is_err());
    release.send(()).unwrap();
    assert_eq!(maintenance.join().unwrap(), Ok(()));
    quiescent
        .recv_timeout(Duration::from_secs(10))
        .expect("the scope's release wakes the wait");
    waiter.join().unwrap();
}
