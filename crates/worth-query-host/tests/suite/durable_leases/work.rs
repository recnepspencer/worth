use super::{office, Duration, Error, TTL};

#[test]
fn the_driver_tracks_the_lease_successor_without_issuing_a_send() {
    let o = office();
    let mut work = o.home.home_work(|| {}).unwrap();
    let mut turn = || {
        assert!(work.advance(None, &|_| unreachable!()).unwrap().is_empty());
        work.next_wake().unwrap().get()
    };
    let maintenance = turn();
    let grant = o.acquire(None).unwrap();
    let end = u64::try_from(grant.expires_at.unix_micros()).unwrap();
    assert_eq!(turn(), end);
    o.time.advance(TTL).unwrap();
    assert_eq!(turn(), end);
    assert_eq!(turn(), maintenance);
    assert_eq!(o.state(), Some(grant));
}

#[test]
fn planning_io_failures_report_and_retry_without_issuing_a_partial_plan() {
    use super::super::effects_and_schedules::{enroll, File, Ops};
    use super::{CursorKey, Home, HomeConfig, ManualClock, RamDisk, RamMedia, Timestamp, HOME};
    use std::cell::Cell;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use worth_query_host::{Clock, HomeTask, Run, Temporal, Tick};

    struct Interrupt(Arc<ManualClock>, AtomicBool);
    impl Clock for Interrupt {
        fn monotonic(&self) -> worth_value::MonotonicInstant {
            self.0.monotonic()
        }
        fn wall(&self) -> Result<Timestamp, worth_value::Error> {
            if self.1.swap(false, Ordering::SeqCst) {
                return Err(worth_value::Error::OutOfRange { what: "clock" });
            }
            self.0.wall()
        }
    }
    let time = Arc::new(Interrupt(super::clock(), false.into()));
    let config = HomeConfig::new(HOME, time.clone(), CursorKey::new([7; 32]));
    let (home, _) = Home::<Ops>::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let who = enroll(&home, "author");
    let session = home.session(who).unwrap();
    session
        .act::<File, _>(Run::Fresh, who, None, |w| {
            w.schedule::<File>(b"ready", Temporal::AtOrAfter(Tick::ZERO))
        })
        .unwrap()
        .executed()
        .unwrap();
    let mut work = home.home_work(|| {}).unwrap();
    let reports = Cell::new(0);
    let report = |error: &Error| {
        assert!(!error.is_fatal());
        reports.set(reports.get() + 1);
    };
    let start = home.clock().unwrap().unix_micros();
    time.1.store(true, Ordering::SeqCst);
    assert!(work.advance(None, &report).unwrap().is_empty());
    assert_eq!(reports.get(), 1);
    let retry = work.next_wake().unwrap();
    assert_eq!(retry.get(), u64::try_from(start).unwrap() + 250_000);
    enroll(&home, "another");
    time.0.advance(Duration::from_micros(249_999)).unwrap();
    assert!(work.advance(None, &report).unwrap().is_empty());
    assert_eq!(work.next_wake(), Some(retry));
    time.0.advance(Duration::from_micros(1)).unwrap();
    let jobs = work.advance(None, &report).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].0.task(), HomeTask::Schedules);
    assert_eq!(reports.get(), 1);
}

#[test]
fn a_home_closed_during_planning_is_terminal() {
    let o = office();
    let mut work = o.home.home_work(|| {}).unwrap();
    drop(o.admin);
    o.home.close().unwrap();
    let result = work.advance(None, &|_| unreachable!());
    assert!(result.is_err_and(|e| e.is_fatal()));
}
