use super::{office, Duration, Error, TTL};

#[test]
fn the_driver_tracks_the_lease_successor_without_issuing_a_send() {
    let o = office();
    let mut work = o.home.home_work(|| {}).unwrap();
    let mut turn = || {
        assert!(work
            .advance(|| Ok(None), || Ok(None), &|_| unreachable!())
            .unwrap()
            .is_empty());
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
    use std::cell::Cell;
    use worth_query_host::{HomeTask, Tick};
    let o = office();
    let mut work = o.home.home_work(|| {}).unwrap();
    let reports = Cell::new(0);
    let report = |error: &Error| {
        assert!(!error.is_fatal());
        reports.set(reports.get() + 1);
    };
    let failure = || {
        Err(Error::from(worth_store::Error::Media {
            op: worth_store::MediaOp::Read,
            name: "cold page".into(),
            kind: std::io::ErrorKind::Other,
            detail: "file handle limit".into(),
        }))
    };
    let start = o.home.clock().unwrap().unix_micros();
    let ready = || Ok(Some(Tick::ZERO));
    assert!(work.advance(ready, failure, &report).unwrap().is_empty());
    assert_eq!(reports.get(), 1);
    let retry = work.next_wake().unwrap();
    assert_eq!(retry.get(), u64::try_from(start).unwrap() + 250_000);
    o.acquire(None).unwrap();
    o.time.advance(Duration::from_micros(249_999)).unwrap();
    assert!(work
        .advance(|| unreachable!(), || unreachable!(), &report)
        .unwrap()
        .is_empty());
    assert_eq!(work.next_wake(), Some(retry));
    o.time.advance(Duration::from_micros(1)).unwrap();
    let jobs = work.advance(ready, || Ok(None), &report).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].task(), HomeTask::Schedules);
    assert_eq!(reports.get(), 1);
}

#[test]
fn a_dead_store_during_planning_is_terminal() {
    let o = office();
    let mut work = o.home.home_work(|| {}).unwrap();
    let result = work.advance(
        || Err(Error::from(worth_store::Error::Crashed)),
        || unreachable!(),
        &|_| unreachable!(),
    );
    assert!(result.is_err_and(|e| e.is_fatal()));
}
