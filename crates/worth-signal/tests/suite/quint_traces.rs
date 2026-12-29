//! Rust ITF conformance for AsyncAndTemporalLifecycle. WORTH_BLESS_TRACES rewrites the fixtures.

use std::num::NonZeroU32;

use worth_signal::{
    AsyncPolicy, Backoff, Batch, Completion, Gate, Phase, RetryPolicy, Temporal, TemporalState,
    Tick, TickSpan,
};

use crate::Fetch;

const OBLIGATION_TRACE: &str =
    include_str!("../../../../proofs/quint/conformance/obligation_lifecycle.itf.json");
const DEBOUNCE_TRACE: &str =
    include_str!("../../../../proofs/quint/conformance/debounce_burst.itf.json");

mod itf;
mod serialized;
use itf::{int, itf, record, same_as_committed};

/// The model's view of `fetch`'s record after `event`, its waiters
/// numbered from 1 in reader order.
fn obligation_state(
    event: &str,
    arg: i64,
    ok: bool,
    fetch: &Fetch,
    restart: bool,
) -> Vec<(&'static str, String)> {
    let part = fetch.obligation();
    // Both traces prepare the query verbatim. Before settlement a new
    // edit has yet to reach the gate, so it cannot have deferred work.
    let deferred = part.request.is_some()
        && event != "complete"
        && part.request.as_ref() != fetch.graph.peek(fetch.query).expect("query");
    let (phase, running, tries) = match part.phase {
        Phase::Idle => ("Idle", -1, 0),
        Phase::Running {
            attempt,
            try_number,
            ..
        } => ("Running", attempt.get() as i64, try_number),
        Phase::Backoff { failed, .. } => ("Backoff", -1, failed),
        Phase::Ready => ("Ready", -1, 0),
        Phase::Failed { tries } => ("Failed", -1, tries),
        Phase::Cancelled => ("Cancelled", -1, 0),
    };
    let waiters: Vec<String> = part
        .waiters
        .iter()
        .map(|waiter| {
            let number = fetch.readers.iter().position(|reader| reader == waiter);
            int(number.expect("waiters are readers") as i64 + 1)
        })
        .collect();
    vec![
        ("event", format!("\"{event}\"")),
        ("arg", int(arg)),
        ("ok", ok.to_string()),
        ("restart", restart.to_string()),
        ("phase", format!("\"{phase}\"")),
        ("running", int(running)),
        ("tries", int(i64::from(tries))),
        ("next", int(part.next_attempt as i64)),
        (
            "waiters",
            format!("{{ \"#set\": [{}] }}", waiters.join(", ")),
        ),
        ("published", part.result.is_some().to_string()),
        ("stale", part.stale_since.is_some().to_string()),
        ("rerun", part.rerun.to_string()),
        ("deferred", deferred.to_string()),
        ("staleAccepted", "false".to_string()),
    ]
}

/// One step of the model's script, carried out on the graph.
enum Step {
    /// A new request: `query` set to this.
    Request(i64),
    /// Reader `.0` (from 0) starts or stops reading.
    Reader(usize, bool),
    /// Attempt `.0` ends, successfully or not.
    Complete(u64, bool),
    /// Only the clock moves.
    Clock,
}

#[test]
fn obligation_lifecycle_trace_matches_the_committed_model_trace() {
    let retry = RetryPolicy {
        limit: worth_signal::RetryLimit::Attempts(NonZeroU32::new(3).expect("nonzero")),
        backoff: Backoff::Fixed(TickSpan::ONE),
    };
    let policy = AsyncPolicy {
        retry,
        timeout: TickSpan::new(5),
        ..AsyncPolicy::once()
    };
    let throttle = Temporal::Throttle {
        window: TickSpan::ONE,
        leading: true,
    };
    let mut fetch = Fetch::with_pace(policy, 2, Some(throttle));
    let mut idle = Batch::new();
    idle.set(fetch.flags[0], 0).set(fetch.flags[1], 0);
    fetch.commit(idle).expect("no reader reads yet");
    let script: Vec<(Step, &str, i64, bool, u64)> = vec![
        (Step::Request(2), "defer", 0, true, 0),
        (Step::Reader(0, true), "await", 1, true, 0),
        (Step::Clock, "invalidate", 0, true, 1),
        (Step::Reader(1, true), "await", 2, true, 1),
        (Step::Request(3), "invalidate", 0, true, 2),
        (Step::Complete(0, true), "settle", 0, true, 3),
        (Step::Clock, "timeout", 0, true, 7),
        (Step::Clock, "retry", 0, true, 8),
        (Step::Complete(2, false), "settle", 2, false, 9),
        (Step::Clock, "retry", 0, true, 10),
        (Step::Complete(3, false), "settle", 3, false, 11),
        (Step::Request(4), "invalidate", 0, true, 12),
        (Step::Reader(0, false), "release", 1, true, 13),
        (Step::Reader(1, false), "release", 2, true, 13),
        (Step::Reader(0, true), "await", 1, true, 14),
        (Step::Complete(5, true), "settle", 5, true, 15),
    ];
    let mut states = vec![obligation_state("start", 0, true, &fetch, true)];
    for (step, name, arg, ok, now) in script {
        fetch.now = now;
        let mut batch = Batch::new();
        match step {
            Step::Request(query) => {
                batch.set(fetch.query, query);
            }
            Step::Reader(reader, reads) => {
                batch.set(fetch.flags[reader], i64::from(reads));
            }
            Step::Complete(attempt, succeeded) => {
                let completion = if succeeded {
                    Completion::Succeeded(1)
                } else {
                    Completion::Failed
                };
                batch.complete(fetch.fetch, fetch.tokens[&attempt].clone(), completion);
            }
            Step::Clock => {}
        }
        // A refused completion leaves the record as it was, as in the model.
        let before = fetch.phase();
        if let Err(error) = fetch.commit(batch) {
            assert!(
                matches!(error, worth_signal::Error::StaleAttempt { .. }),
                "{error:?}"
            );
            assert_eq!(name, "settle");
            assert_eq!(fetch.phase(), before, "a refused commit changed the record");
        }
        states.push(obligation_state(name, arg, ok, &fetch, true));
    }
    assert_eq!(fetch.phase(), Phase::Ready);
    same_as_committed(
        "obligation_lifecycle.itf.json",
        OBLIGATION_TRACE,
        &itf(&states),
    );
}

#[test]
fn debounce_burst_trace_matches_the_committed_model_trace() {
    let debounce = Temporal::Debounce(TickSpan::new(3).expect("positive"));
    let mut state = TemporalState::default();
    let mut last_change = -1;
    let quiet = vec![
        ("now", int(-1)),
        ("changed", "false".to_string()),
        ("pending", int(-1)),
        ("due", int(-1)),
        ("fired", "false".to_string()),
        ("lastChange", int(-1)),
        ("early", "false".to_string()),
    ];
    let mut states = vec![quiet];
    for (index, (now, changed)) in [
        (0, false),
        (1, true),
        (2, true),
        (5, false),
        (6, false),
        (7, true),
        (10, false),
    ]
    .into_iter()
    .enumerate()
    {
        if changed || index == 0 {
            last_change = now;
        }
        let decision = debounce.decide(state, changed, Tick::new(now as u64));
        state = decision.state();
        let due = match decision.gate() {
            Gate::Deferred { until } => until.get() as i64,
            Gate::Eligible | Gate::Suppressed => -1,
        };
        let pending = state.pending_since().map_or(-1, |since| since.get() as i64);
        states.push(vec![
            ("now", int(now)),
            ("changed", changed.to_string()),
            ("pending", int(pending)),
            ("due", int(due)),
            ("fired", (decision.gate() == Gate::Eligible).to_string()),
            ("lastChange", int(last_change)),
            ("early", "false".to_string()),
        ]);
    }
    let joint = joint_trace();
    let mut combined: Vec<_> = states
        .iter()
        .map(|db| vec![("db", record(db)), ("joint", joint[0].clone())])
        .collect();
    for observation in joint.into_iter().skip(1) {
        combined.push(vec![
            ("db", record(states.last().expect("burst"))),
            ("joint", observation),
        ]);
    }
    same_as_committed("debounce_burst.itf.json", DEBOUNCE_TRACE, &itf(&combined));
}

/// The joint projection records the actual read edges, command stream,
/// active reader, published result and indexed wake after each revision.
fn joint_trace() -> Vec<String> {
    use worth_signal::{Command, Graph, Reading, RetryLimit, Signal};
    let mut graph: Graph<u64, i64> = Graph::new();
    let enabled = graph.add_input(1).unwrap();
    let select = graph.add_input(1).unwrap();
    let north = graph.add_input(50).unwrap();
    let south = graph.add_input(50).unwrap();
    let reader = graph.add_input(1).unwrap();
    let policy = AsyncPolicy {
        timeout: TickSpan::new(2),
        retry: RetryPolicy {
            limit: RetryLimit::WhileDemanded,
            backoff: Backoff::Fixed(TickSpan::ONE),
        },
        ..AsyncPolicy::once()
    };
    let request = graph
        .add(
            Signal::request(policy, move |r| {
                let key = if *r.get(select)? == 1 { north } else { south };
                Ok(*r.get(key)?)
            })
            .when(enabled, |flag| *flag == 1)
            .pace(Temporal::Debounce(TickSpan::ONE)),
        )
        .unwrap();
    let readers = [1, 2].map(|id| {
        graph
            .add(Signal::derive(move |r| {
                if *r.get(reader)? == id {
                    Ok(crate::shown(r.serving(request)?))
                } else {
                    Ok(0)
                }
            }))
            .unwrap()
    });
    let mut result = Vec::new();
    let mut token = None;
    let mut starts = 0;
    for (seq, op) in [
        "initial", "switch", "close", "open", "due", "handoff", "tie", "due", "late", "due",
        "early", "close", "open", "due", "timeout",
    ]
    .into_iter()
    .enumerate()
    {
        let mut batch = Batch::new();
        let next = graph.next_wake().map(Tick::get).unwrap_or_default();
        match op {
            "initial" => (),
            "switch" => {
                batch.set(select, 2);
            }
            "close" | "open" => {
                batch.set(enabled, i64::from(op == "open"));
            }
            "handoff" => {
                batch.set(reader, 2);
            }
            "due" | "timeout" => {
                batch.advance_clock(Tick::new(next));
            }
            "early" | "tie" | "late" => {
                let at = match op {
                    "early" => next - 1,
                    "late" => next + 1,
                    _ => next,
                };
                batch.advance_clock(Tick::new(at)).complete(
                    request,
                    token.take().unwrap(),
                    Completion::Succeeded(9),
                );
            }
            _ => unreachable!(),
        }
        graph.commit(crate::stamp(seq as u64 + 1), batch).unwrap();
        for cmd in graph.settle_eager(&crate::serial()).unwrap().commands() {
            if let Command::Start {
                token: issued,
                request,
                ..
            } = cmd
            {
                assert_eq!(*request, 50);
                token = Some(issued.clone());
                starts += 1;
            }
        }
        let part = graph.export_obligations().remove(0);
        let enabled_now = graph.peek(enabled).unwrap() == Some(&1);
        let (phase, tries) = match part.phase {
            Phase::Running { try_number, .. } => ("Running", try_number),
            Phase::Ready => ("Ready", 0),
            Phase::Backoff { failed, .. } => ("Backoff", failed),
            Phase::Failed { tries } => ("Failed", tries),
            Phase::Idle | Phase::Cancelled => ("Waiting", 0),
        };
        let reads = |id| graph.explain(id).unwrap().readings;
        let edge = reads(request)
            .iter()
            .find_map(|r| match r {
                Reading::Node { node, .. } if *node == north => Some(1),
                Reading::Node { node, .. } if *node == south => Some(2),
                Reading::Node { .. }
                | Reading::Row { .. }
                | Reading::Range { .. }
                | Reading::Region { .. } => None,
            })
            .unwrap_or(0);
        let active = readers
            .iter()
            .enumerate()
            .filter(|(_, id)| {
                reads(**id)
                    .iter()
                    .any(|r| matches!(r,Reading::Node {node,..} if *node==request))
            })
            .map(|(i, _)| i as i64 + 1)
            .sum();
        let released = graph.peek(request).unwrap().is_some();
        assert_eq!(released, enabled_now && phase == "Ready", "{op}");
        result.push(record(&[
            ("op", format!("{op:?}")),
            ("now", int(graph.clock().get() as i64)),
            ("open", enabled_now.to_string()),
            ("selected", int(*graph.peek(select).unwrap().unwrap())),
            ("edge", int(edge)),
            ("reader", int(active)),
            (
                "phase",
                format!("{:?}", if enabled_now { phase } else { "Closed" }),
            ),
            (
                "wake",
                int(graph.next_wake().map_or(-1, |w| w.get() as i64)),
            ),
            ("starts", int(starts)),
            ("tries", int(i64::from(tries))),
            (
                "finite",
                matches!(policy.retry.limit, RetryLimit::Attempts(_)).to_string(),
            ),
            (
                "late",
                (released && matches!(op, "late" | "tie")).to_string(),
            ),
        ]));
    }
    result
}

#[test]
fn latest_job_rejects_the_first_a_after_reuse() {
    use worth_signal::{Error, JobEnd, JobStanding, LatestJob};
    let mut jobs = LatestJob::<i64, i64>::new();
    let mut tickets = Vec::new();
    let mut states = Vec::new();
    let now = Tick::new(1);
    for (event, arg) in [
        ("start", 0),
        ("want", 1),
        ("want", 2),
        ("want", 1),
        ("finish", 1),
        ("finish", 2),
        ("finish", 0),
    ] {
        if event == "want" {
            jobs.want(now, arg, |ticket, stop| {
                tickets.push(Some((ticket, stop)));
                Ok::<_, Error>(())
            })
            .unwrap();
        } else if event == "finish" {
            let (ticket, stop) = tickets[usize::try_from(arg).unwrap()].take().unwrap();
            assert_eq!(stop.is_cancelled(), arg != 2);
            jobs.finish(now, ticket, JobEnd::Answered(arg)).unwrap();
        }
        let (key, answer) = match jobs.standing().unwrap() {
            None => (0, -1),
            Some((key, JobStanding::Running)) => (*key, -1),
            Some((key, JobStanding::Answered(value))) => (*key, *value),
            other => panic!("unexpected standing {other:?}"),
        };
        states.push(vec![(
            "trace",
            record(&[
                ("event", format!("\"{event}\"")),
                ("arg", int(arg)),
                ("key", int(key)),
                ("answer", int(answer)),
            ]),
        )]);
    }
    assert_eq!(
        jobs.standing().unwrap(),
        Some((&1, JobStanding::Answered(&2)))
    );
    same_as_committed(
        "latest_job.itf.json",
        include_str!("../../../../proofs/quint/conformance/latest_job.itf.json"),
        &itf(&states),
    );
}
