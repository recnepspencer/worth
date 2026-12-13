use super::super::effects_and_schedules::{enroll, File, Ops};
use super::{
    office, CursorKey, Duration, Error, Home, HomeConfig, ManualClock, RamDisk, RamMedia,
    Timestamp, HOME, TTL,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use worth_query_host::{Clock, HomeTask, Run, Temporal, Tick};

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

fn scheduled_home(time: Arc<dyn Clock>) -> Home<Ops> {
    let config = HomeConfig::new(HOME, time, CursorKey::new([7; 32]));
    let (home, _) = Home::<Ops>::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let who = enroll(&home, "author");
    home.session(who)
        .unwrap()
        .act::<File, _>(Run::Fresh, who, None, |w| {
            w.schedule::<File>(b"ready", Temporal::AtOrAfter(Tick::ZERO))
        })
        .unwrap()
        .executed()
        .unwrap();
    home
}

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

#[test]
fn planning_io_failures_report_and_retry_without_issuing_a_partial_plan() {
    use std::cell::Cell;
    let time = Arc::new(Interrupt(super::clock(), false.into()));
    let home = scheduled_home(time.clone());
    let mut work = home.home_work(|| {}).unwrap();
    let reports = Cell::new(0);
    let report = |error: &Error| {
        assert!(!error.is_fatal());
        reports.set(reports.get() + 1);
        time.0.advance(Duration::from_micros(100_000)).unwrap();
    };
    let start = home.clock().unwrap().unix_micros();
    time.1.store(true, Ordering::SeqCst);
    assert!(work.advance(None, &report).unwrap().is_empty());
    assert_eq!(reports.get(), 1);
    let retry = work.next_wake().unwrap();
    assert_eq!(retry.get(), u64::try_from(start).unwrap() + 250_000);
    enroll(&home, "another");
    time.0.advance(Duration::from_micros(149_999)).unwrap();
    assert!(work.advance(None, &report).unwrap().is_empty());
    assert_eq!(work.next_wake(), Some(retry));
    time.0.advance(Duration::from_micros(1)).unwrap();
    let jobs = work.advance(None, &report).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].0.task(), HomeTask::Schedules);
    assert_eq!(reports.get(), 1);
}

#[test]
fn a_home_closed_before_planning_is_refused() {
    let o = office();
    let mut work = o.home.home_work(|| {}).unwrap();
    drop(o.admin);
    o.home.close().unwrap();
    let result = work.advance(None, &|_| unreachable!());
    assert!(result.is_err_and(|e| e.is_fatal()));
}

#[test]
fn a_crashed_store_ends_an_issued_schedule_without_reporting_or_retrying() {
    let home = scheduled_home(super::clock());
    let mut work = home.home_work(|| {}).unwrap();
    let mut jobs = work.advance(None, &|_| unreachable!()).unwrap();
    let (job, _) = jobs.pop().unwrap();
    assert_eq!(job.task(), HomeTask::Schedules);
    let before = work.next_wake();
    let crash = Error::from(worth_store::Error::Crashed);
    let result = work.complete(job, Err(crash), &|_| unreachable!());
    assert!(matches!(result, Err(Error::Store(e)) if matches!(*e, worth_store::Error::Crashed)));
    assert_eq!(work.next_wake(), before);
}

#[test]
fn completion_reports_each_failure_before_sampling_a_broken_clock() {
    use std::cell::Cell;
    let time = Arc::new(Interrupt(super::clock(), false.into()));
    let home = scheduled_home(time.clone());
    let first = enroll(&home, "first");
    let fatal = enroll(&home, "fatal");
    let mut work = home.home_work(|| {}).unwrap();
    let (job, _) = work
        .advance(None, &|_| unreachable!())
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(job.task(), HomeTask::Schedules);
    let failures = Error::ScheduleFailures(vec![
        (first, Error::InvalidReport),
        (fatal, worth_store::Error::Crashed.into()),
    ]);
    time.1.store(true, Ordering::SeqCst);
    let reports = Cell::new(0);
    let result = work.complete(job, Err(failures), &|error| {
        assert!(matches!(error, Error::ScheduleFailures(events)
            if matches!(events.as_slice(), [(id, Error::InvalidReport)] if *id == first)));
        reports.set(reports.get() + 1);
    });
    assert_eq!(reports.get(), 1);
    assert!(
        matches!(result, Err(Error::ScheduleFailures(ref events))
        if matches!(events.as_slice(), [(id, Error::Store(cause))] if *id == fatal && matches!(**cause, worth_store::Error::Crashed))),
        "{result:?}"
    );
    assert!(
        time.1.load(Ordering::SeqCst),
        "completion consumed a clock reading"
    );
}

#[test]
fn a_retry_deadline_precedes_the_observers_clock_advance() {
    let time = super::clock();
    let home = scheduled_home(time.clone());
    let mut work = home.home_work(|| {}).unwrap();
    let (job, run) = work
        .advance(None, &|_| unreachable!())
        .unwrap()
        .pop()
        .unwrap();
    let failure = run();
    assert!(matches!(failure, Err(Error::ScheduleFailures(_))));
    work.complete(job, failure, &|_| {
        time.advance(Duration::from_micros(249_999)).unwrap()
    })
    .unwrap();
    assert!(work.advance(None, &|_| unreachable!()).unwrap().is_empty());
    time.advance(Duration::from_micros(1)).unwrap();
    assert_eq!(work.advance(None, &|_| unreachable!()).unwrap().len(), 1);
}

#[test]
fn a_completion_clock_failure_still_reports_the_recoverable_refusal() {
    let time = Arc::new(Interrupt(super::clock(), false.into()));
    let home = scheduled_home(time.clone());
    let mut work = home.home_work(|| {}).unwrap();
    let (job, run) = work
        .advance(None, &|_| unreachable!())
        .unwrap()
        .pop()
        .unwrap();
    let failure = run();
    let reports = std::cell::Cell::new(0);
    time.1.store(true, Ordering::SeqCst);
    let result = work.complete(job, failure, &|error| {
        assert!(matches!(error, Error::ScheduleFailures(_)));
        assert!(!time.1.load(Ordering::SeqCst));
        reports.set(reports.get() + 1);
    });
    assert!(
        matches!(result, Err(Error::Relational(e)) if matches!(*e, worth_relational::Error::TimeUnavailable))
    );
    assert_eq!(reports.get(), 1);
}
