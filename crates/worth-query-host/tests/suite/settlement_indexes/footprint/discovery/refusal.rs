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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let doc = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            first.set(d.insert(booking(doc, 1, 50, 51, 0.))?).unwrap();
            d.insert(booking(doc, 2, start, start + 1, 0.))?;
            d.insert(booking(doc, 3, 40, 41, 0.))
        })
        .and_then(Acted::executed);
    if change.is_err() {
        assert_eq!(s.pin()?.commit(), before);
    }
    let (reader, _) = change?;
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
            matches!(&result, Err(Error::ProducerRefused { reason })
            if reason.as_ref() == "no predecessor spans"),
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
            Err(Error::ProducerRefused { reason }) if reason.as_ref() == "no predecessor spans" => {
                0
            }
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
