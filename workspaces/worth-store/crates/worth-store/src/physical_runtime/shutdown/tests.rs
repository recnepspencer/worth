use std::convert::Infallible;
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Barrier};
use std::thread;
use std::time::Duration;

use super::{ShutdownFence, ShutdownFenceDenial, ShutdownFlushPolicy, ShutdownReport};
use crate::physical_runtime::executor::RefusalDisposition;

const WAIT_LIMIT: Duration = Duration::from_secs(10);

#[test]
fn surviving_handles_are_fenced_and_only_live_operations_are_drained() {
    let fence = Arc::new(ShutdownFence::new());
    let active_handle = Arc::clone(&fence);
    let late_handle = Arc::clone(&fence);
    drop(active_handle.enter_op().unwrap());
    let first = active_handle.enter_op().unwrap();
    let last = active_handle.enter_op().unwrap();

    fence.begin_shutdown();
    fence.begin_shutdown();
    let Err(denial) = late_handle.enter_op() else {
        panic!("operation admitted after fencing");
    };
    assert_eq!(denial, ShutdownFenceDenial::ShuttingDown);
    assert_eq!(
        denial.disposition(),
        RefusalDisposition::CancelledOrShuttingDown
    );

    let (closing, observe_close) = mpsc::channel();
    let (finished, observe_finish) = mpsc::channel();
    let finisher = thread::spawn(move || {
        let report = fence.finish_shutdown(ShutdownFlushPolicy::FlushAndClose, |policy| {
            assert_eq!(policy, ShutdownFlushPolicy::FlushAndClose);
            closing.send(()).unwrap();
            Ok::<_, Infallible>((31, 92))
        });
        finished.send(report.unwrap()).unwrap();
    });

    drop(first);
    assert_eq!(
        observe_close.recv_timeout(Duration::from_millis(25)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    drop(last);
    let report = observe_finish.recv_timeout(WAIT_LIMIT).unwrap();
    finisher.join().unwrap();
    assert_eq!(
        report,
        ShutdownReport {
            already_shut_down: false,
            drained_inflight_ops: 2,
            final_materialized_generation: 31,
            durable_wal_lsn: 92,
        }
    );
    let repeat = late_handle
        .finish_shutdown::<_, Infallible>(ShutdownFlushPolicy::ImmediateFenceClose, |_| {
            panic!("successful close was repeated")
        })
        .unwrap();
    assert_eq!(
        repeat,
        ShutdownReport {
            already_shut_down: true,
            ..report
        }
    );
    let Err(denial) = active_handle.enter_op() else {
        panic!("operation admitted after close");
    };
    assert_eq!(denial, ShutdownFenceDenial::AlreadyShutDown);
    assert_eq!(
        denial.disposition(),
        RefusalDisposition::CancelledOrShuttingDown
    );
}

#[test]
fn concurrent_finishers_close_once_after_all_admitted_work_finishes() {
    const WORKERS: usize = 16;
    const FINISHERS: usize = 8;

    let fence = Arc::new(ShutdownFence::new());
    let start = Arc::new(Barrier::new(WORKERS + FINISHERS));
    let admitted = Arc::new(AtomicUsize::new(0));
    let completed = Arc::new(AtomicUsize::new(0));
    let workers_finished = Arc::new(AtomicUsize::new(0));
    let close_calls = Arc::new(AtomicUsize::new(0));
    let (finished, reports) = mpsc::channel();

    let workers: Vec<_> = (0..WORKERS)
        .map(|_| {
            let fence = Arc::clone(&fence);
            let start = Arc::clone(&start);
            let admitted = Arc::clone(&admitted);
            let completed = Arc::clone(&completed);
            let workers_finished = Arc::clone(&workers_finished);
            thread::spawn(move || {
                let active = fence.enter_op().unwrap();
                admitted.fetch_add(1, Ordering::Relaxed);
                start.wait();
                for _ in 0..256 {
                    match fence.enter_op() {
                        Ok(_guard) => {
                            admitted.fetch_add(1, Ordering::Relaxed);
                            completed.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(denial) => assert_eq!(denial, ShutdownFenceDenial::ShuttingDown),
                    }
                }
                completed.fetch_add(1, Ordering::Relaxed);
                workers_finished.fetch_add(1, Ordering::Relaxed);
                drop(active);
            })
        })
        .collect();

    let finishers: Vec<_> = (0..FINISHERS)
        .map(|_| {
            let fence = Arc::clone(&fence);
            let start = Arc::clone(&start);
            let admitted = Arc::clone(&admitted);
            let completed = Arc::clone(&completed);
            let workers_finished = Arc::clone(&workers_finished);
            let close_calls = Arc::clone(&close_calls);
            let finished = finished.clone();
            thread::spawn(move || {
                start.wait();
                let report = fence
                    .finish_shutdown(ShutdownFlushPolicy::ImmediateFenceClose, |_| {
                        assert_eq!(close_calls.fetch_add(1, Ordering::Relaxed), 0);
                        assert_eq!(workers_finished.load(Ordering::Relaxed), WORKERS);
                        assert_eq!(
                            admitted.load(Ordering::Relaxed),
                            completed.load(Ordering::Relaxed)
                        );
                        Ok::<_, Infallible>((14, 41))
                    })
                    .unwrap();
                finished.send(report).unwrap();
            })
        })
        .collect();
    drop(finished);

    let reports: Vec<_> = (0..FINISHERS)
        .map(|_| reports.recv_timeout(WAIT_LIMIT).unwrap())
        .collect();
    for thread in workers.into_iter().chain(finishers) {
        thread.join().unwrap();
    }
    assert_eq!(close_calls.load(Ordering::Relaxed), 1);
    assert_eq!(reports.iter().filter(|r| !r.already_shut_down).count(), 1);
    for report in &reports {
        assert_eq!(report.drained_inflight_ops, reports[0].drained_inflight_ops);
        assert_eq!(report.final_materialized_generation, 14);
        assert_eq!(report.durable_wal_lsn, 41);
    }
}

#[test]
fn unwinding_an_admitted_operation_releases_its_guard() {
    let fence = Arc::new(ShutdownFence::new());
    let panic = catch_unwind(|| {
        let _active = fence.enter_op().unwrap();
        fence.begin_shutdown();
        panic!("operation panicked");
    });
    assert!(panic.is_err());

    let (finished, report) = mpsc::channel();
    let finisher = thread::spawn(move || {
        let result = fence.finish_shutdown(ShutdownFlushPolicy::FlushAndClose, |_| {
            Ok::<_, Infallible>((8, 9))
        });
        finished.send(result.unwrap()).unwrap();
    });
    assert_eq!(
        report
            .recv_timeout(WAIT_LIMIT)
            .unwrap()
            .drained_inflight_ops,
        1
    );
    finisher.join().unwrap();
}

#[test]
fn failed_close_returns_its_error_and_a_waiting_finisher_can_retry() {
    failed_close_leaves_admission_fenced_and_allows_retry(false);
}

#[test]
fn unwinding_close_leaves_admission_fenced_and_wakes_a_waiting_finisher() {
    failed_close_leaves_admission_fenced_and_allows_retry(true);
}

fn failed_close_leaves_admission_fenced_and_allows_retry(panic_in_close: bool) {
    let fence = Arc::new(ShutdownFence::new());
    let active = fence.enter_op().unwrap();
    fence.begin_shutdown();
    drop(active);
    let (closing, close_entered) = mpsc::channel();
    let (release_close, release) = mpsc::channel();
    let (first_finished, first_result) = mpsc::channel();
    let first = thread::spawn({
        let fence = Arc::clone(&fence);
        move || {
            let result = catch_unwind(|| {
                fence.finish_shutdown(ShutdownFlushPolicy::ImmediateFenceClose, move |_| {
                    closing.send(()).unwrap();
                    release.recv_timeout(WAIT_LIMIT).unwrap();
                    assert!(!panic_in_close, "close panicked");
                    Err("flush failed")
                })
            });
            first_finished.send(result).unwrap();
        }
    });
    close_entered.recv_timeout(WAIT_LIMIT).unwrap();

    let (waiting, retry_started) = mpsc::channel();
    let (retry_finished, retry_result) = mpsc::channel();
    let retry = thread::spawn({
        let fence = Arc::clone(&fence);
        move || {
            waiting.send(()).unwrap();
            let report = fence.finish_shutdown(ShutdownFlushPolicy::FlushAndClose, |policy| {
                assert_eq!(policy, ShutdownFlushPolicy::FlushAndClose);
                assert!(matches!(
                    fence.enter_op(),
                    Err(ShutdownFenceDenial::ShuttingDown)
                ));
                Ok::<_, Infallible>((5, 23))
            });
            retry_finished.send(report.unwrap()).unwrap();
        }
    });
    retry_started.recv_timeout(WAIT_LIMIT).unwrap();
    assert_eq!(
        retry_result.recv_timeout(Duration::from_millis(25)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    release_close.send(()).unwrap();

    let first_result = first_result.recv_timeout(WAIT_LIMIT).unwrap();
    if panic_in_close {
        assert_eq!(
            first_result.unwrap_err().downcast_ref::<&str>(),
            Some(&"close panicked")
        );
    } else {
        assert_eq!(first_result.unwrap(), Err("flush failed"));
    }
    assert_eq!(
        retry_result.recv_timeout(WAIT_LIMIT).unwrap(),
        ShutdownReport {
            already_shut_down: false,
            drained_inflight_ops: 1,
            final_materialized_generation: 5,
            durable_wal_lsn: 23,
        }
    );
    first.join().unwrap();
    retry.join().unwrap();
}
