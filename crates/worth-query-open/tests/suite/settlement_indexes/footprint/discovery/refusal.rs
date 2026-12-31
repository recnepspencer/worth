//! The first span misses both probes. Only the second writer can satisfy
//! the reader, and its input is still pending on the first attempt.
use super::*;

fn run(plan: Plan, start: i64) -> Result<u64, Error> {
    execute(plan, start, Calls::default())
}

fn execute(plan: Plan, start: i64, calls: Calls) -> Result<u64, Error> {
    let first = Arc::new(OnceLock::new());
    let home = open_document(&RamDisk::new(), calls, plan, Some(first.clone()));
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    let before = s.pin()?.commit();
    let change = s
        .act(Run::fresh(EditDoc {
            ops: worth_query_decl::BoundedVec::new(vec![
                TimetableOp::InsertTrack {
                    scope: None,
                    calendar: 1,
                    support: 1,
                },
                TimetableOp::InsertBookingOnLastTrack {
                    position: 1,
                    start: 50,
                    end: 51,
                    area: area(0.),
                    marker: false,
                },
                TimetableOp::InsertBookingOnLastTrack {
                    position: 2,
                    start,
                    end: start + 1,
                    area: area(0.),
                    marker: false,
                },
                TimetableOp::InsertBookingOnLastTrack {
                    position: 3,
                    start: 40,
                    end: 41,
                    area: area(0.),
                    marker: false,
                },
            ])
            .unwrap(),
            capture_first: true,
            run_competitor: false,
        }))
        .and_then(Acted::executed);
    if change.is_err() {
        assert_eq!(s.pin()?.commit(), before);
    }
    let (seeded, _) = change?;
    let reader = seeded.bookings[2];
    Ok(value(&s, reader))
}

#[test]
fn discovered_footprint_defers_refusal_until_strictly_lower_ranks_settle() {
    let serial = run(Plan::Serial, 20).unwrap();
    assert_eq!(serial, 5);
    assert_eq!(run(Plan::FirstPair, 20).unwrap(), serial);
}

#[test]
fn a_discovered_upstream_wait_also_defers_a_missed_probe_refusal() {
    let serial = run(Plan::Serial, 20).unwrap();
    assert_eq!(serial, 5);
    assert_eq!(run(Plan::Independent, 20).unwrap(), serial);
}

#[test]
fn a_miss_that_survives_the_strict_prefix_still_refuses() {
    for plan in [Plan::Serial, Plan::FirstPair, Plan::Independent] {
        let result = run(plan, 30);
        assert!(
            matches!(&result, Err(__e) if __e.producer_refusal::<Summarize>() == Some(Unsummarized::NoPredecessorSpans)),
            "{plan:?} {result:?}"
        );
    }
}

#[test]
fn deferred_attempts_match_the_prefix_trace() {
    let trace = [
        (Plan::FirstPair, 20),
        (Plan::Independent, 20),
        (Plan::FirstPair, 30),
        (Plan::Independent, 30),
    ]
    .map(|(plan, start)| {
        let calls = Calls::default();
        let answer = match execute(plan, start, calls.clone()) {
            Err(ref e) if e.producer_refusal_checked::<Summarize>().is_some() => 0,
            other => other.unwrap(),
        };
        let calls = calls.lock().unwrap();
        let count = |rank| calls.iter().filter(|&&r| r == rank).count() as u64;
        (answer, count(2), count(3))
    });
    check_trace(
        "refusal.itf.json",
        ["answer", "writerRuns", "readerRuns"],
        trace,
    );
}
