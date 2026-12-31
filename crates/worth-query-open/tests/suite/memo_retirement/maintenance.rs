//! The home's own worker retires memos and reclaims their blobs in one
//! maintenance turn, with no operator asking, and does neither while the
//! home is idle.

use std::time::Duration;

use super::blobs::{reclaim, render, sized};
use super::*;
use worth_query_open::ManualClock;
use worth_query_ops::{HomeTask, HomeWork};

use crate::suite::fixture::{clock, config_at};

#[test]
fn the_worker_retires_stale_memos_and_their_blobs_on_its_maintenance_turn() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home: Home<Press> = ran.open(&disk, config());
    let presser = session(&home);
    let ids = sized(&plates(&presser, 3));
    render(&home, &presser.pin().unwrap(), &ids).unwrap();
    drop((presser, home));

    let time = clock();
    let home: Home<NextPress> = ran.open(&disk, config_at(time.clone()));
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_error(|e| panic!("{e}"))
        .build()
        .unwrap();
    worker.drain_due().unwrap();
    assert_eq!(retire(&home, MemoSweepLimits::new(1, 0)).rows_retired, 1);
    time.advance(Duration::from_secs(60)).unwrap();
    worker.wake();
    worker.drain_due().unwrap();
    assert_eq!(
        retire(&home, WHOLE),
        step(0, 0),
        "the turn retired the rest"
    );
    assert_eq!(reclaim(&home), 0, "and reclaimed what they held");
}

/// Runs the maintenance turn that falls due once a minute has passed.
fn next_turn(work: &mut HomeWork<Press>, time: &ManualClock) {
    let never = |error: &Error| panic!("{error}");
    time.advance(Duration::from_secs(60)).unwrap();
    let (job, run) = work.advance(None, &never).unwrap().pop().unwrap();
    assert_eq!(job.task(), HomeTask::Maintenance);
    let done = run();
    work.complete(job, done, &never).unwrap();
}

#[test]
fn an_idle_homes_maintenance_turns_touch_no_media_and_walk_no_history() {
    let ran = Ran::default();
    let time = clock();
    let budget = MemoBudget::default().durable_rows(2);
    let config = config_at(time.clone()).memo_budget(budget);
    let home: Home<Press> = ran.open(&RamDisk::new(), config);
    let presser = session(&home);
    let ids = sized(&plates(&presser, 5));
    render(&home, &presser.pin().unwrap(), &ids).unwrap();
    let mut work = worth_query_ops::OpsHome::new(&home)
        .home_work(|| {})
        .unwrap();
    assert!(work.advance(None, &|_| unreachable!()).unwrap().is_empty());

    let read = |home: &Home<Press>| worth_query_ops::OpsHome::new(home).cache_stats();
    let busy = worth_query_ops::OpsHome::new(&home).media_counters();
    // The first retires the memos, the second collects what it logged.
    next_turn(&mut work, &time);
    next_turn(&mut work, &time);
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&busy)
            .writes
            > 0
    );

    for turn in 1..=3 {
        let (media, pages) = (
            worth_query_ops::OpsHome::new(&home).media_counters(),
            read(&home),
        );
        next_turn(&mut work, &time);
        let spent = worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&media);
        assert_eq!(spent, Default::default(), "idle turn {turn}");
        assert_eq!(read(&home), pages, "idle turn {turn} read no page");
    }

    plates(&presser, 1);
    let woken = worth_query_ops::OpsHome::new(&home).media_counters();
    next_turn(&mut work, &time);
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&woken)
            .writes
            > 0,
        "a write makes the next turn do its work"
    );
}

#[test]
fn a_bounded_memo_pass_yields_then_resumes_until_the_sweep_ends() {
    use worth_query_host::TickSpan;
    use worth_query_open::MaintenancePolicy;
    let disk = RamDisk::new();
    let home: Home<Press> = open(&disk, config());
    let writer = session(&home);
    let ids = plates(&writer, 3);
    persist(&home, &writer.pin().unwrap(), &ids);
    drop((writer, home));

    let time = clock();
    let config = config_at(time.clone()).maintenance(MaintenancePolicy {
        cadence: TickSpan::from_secs(3).unwrap(),
        continuation: TickSpan::from_millis(7).unwrap(),
        memos: MemoSweepLimits::new(1, 0),
        ..Default::default()
    });
    let home: Home<NextPress> = open(&disk, config);
    let mut work = worth_query_ops::OpsHome::new(&home)
        .home_work(|| {})
        .unwrap();
    let never = |error: &Error| panic!("{error}");
    for delay in [3000, 7, 7] {
        assert!(work.advance(None, &never).unwrap().is_empty());
        let wait = Duration::from_millis(delay);
        assert_eq!(work.wake_in(home.clock().unwrap()), Some(wait));
        time.advance(wait).unwrap();
        let mut turns = work.advance(None, &never).unwrap();
        assert_eq!(turns.len(), 1);
        let (job, run) = turns.pop().unwrap();
        assert_eq!(job.task(), HomeTask::Maintenance);
        work.complete(job, run(), &never).unwrap();
    }
    assert!(work.advance(None, &never).unwrap().is_empty());
    assert_eq!(
        work.wake_in(home.clock().unwrap()),
        Some(Duration::from_secs(3))
    );
    assert_eq!(retire(&home, WHOLE), step(0, 0));
}
