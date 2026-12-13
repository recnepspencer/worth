//! Hydrated obligations: only records some run of transitions reaches are
//! taken, and restored waiters end up waiting on exactly what their last
//! evaluation read, whether they settle before their async node, after it,
//! or, being lazy, not at all.

use std::num::NonZeroU32;

use worth_signal::{
    AsyncPolicy, AttemptId, Backoff, Batch, Command, Completion, Error, Graph, NodeId,
    ObligationParts, Phase, RetryPolicy, Signal, Supersede, Tick, TickSpan,
};

use crate::{serial, shown, stamp, Fetch};

/// Three tries, finishing the running attempt before restarting.
fn patient() -> AsyncPolicy {
    AsyncPolicy {
        retry: RetryPolicy {
            limit: worth_signal::RetryLimit::Attempts(NonZeroU32::new(3).expect("nonzero")),
            backoff: Backoff::Fixed(TickSpan::ONE),
        },
        supersede: Supersede::AfterCurrent,
        ..AsyncPolicy::once()
    }
}

#[test]
fn unreachable_records_are_refused_before_anything_changes() {
    let f = Fetch::new(patient(), 1);
    let part = f.obligation();
    let mut target = Fetch::new(patient(), 1);
    let before = target.graph.export_obligations();
    let corrupt: [&dyn Fn(&mut ObligationParts<i64>); 10] = [
        // The running attempt is always the last one issued.
        &|p| p.next_attempt = 2,
        &|p| {
            (p.phase, p.next_attempt) = (
                Phase::Running {
                    attempt: AttemptId::new(u64::MAX),
                    try_number: 1,
                    deadline: None,
                },
                0,
            )
        },
        // A non-running phase cannot carry an issued completion token.
        &|p| (p.phase, p.next_attempt) = (Phase::Idle, 0),
        &|p| p.phase = Phase::Cancelled,
        &|p| (p.phase, p.result, p.stale_since) = (Phase::Ready, Some(1), Some(Tick::ZERO)),
        // A current result while not ready.
        &|p| p.result = Some(1),
        // Try 2 needs at least two attempts issued.
        &|p| {
            p.phase = Phase::Running {
                attempt: AttemptId::new(0),
                try_number: 2,
                deadline: None,
            }
        },
        &|p| {
            p.phase = Phase::Backoff {
                failed: 2,
                retry_at: Tick::new(5),
            }
        },
        &|p| p.phase = Phase::Failed { tries: 3 },
        // A rerun of a result that is not stale.
        &|p| p.rerun = true,
    ];
    for mutate in corrupt {
        let mut part = part.clone();
        mutate(&mut part);
        assert_eq!(
            target.hydrate(vec![part]),
            Err(Error::InvalidRecord { node: f.fetch })
        );
        assert_eq!(target.graph.export_obligations(), before);
    }
    // A node the graph does not have is unknown, not merely not async.
    let foreign = Fetch::new(patient(), 3).readers[2];
    let mut part = part;
    part.node = foreign;
    assert_eq!(
        target.hydrate(vec![part]),
        Err(Error::UnknownNode { node: foreign })
    );
    let mut batch = Batch::new();
    batch.complete(foreign, f.tokens[&0].clone(), Completion::Failed);
    assert_eq!(
        target.commit(batch),
        Err(Error::UnknownNode { node: foreign })
    );
}

/// A node that never reads `fetch`, then `fetch`, then one reader of it.
fn bystander_first(graph: &mut Graph<u64, i64>) -> (NodeId, NodeId, NodeId) {
    let query = graph.add_input(1).expect("query");
    let bystander = graph
        .add(Signal::derive(move |reads| Ok(*reads.get(query)?)))
        .expect("bystander");
    let fetch = graph
        .add(Signal::request(AsyncPolicy::once(), move |reads| {
            Ok(*reads.get(query)?)
        }))
        .expect("fetch");
    let reader = graph
        .add(Signal::derive(move |reads| {
            Ok(shown(reads.serving(fetch)?))
        }))
        .expect("reader");
    (bystander, fetch, reader)
}

#[test]
fn restored_waiter_settling_before_its_async_node_is_released_without_changing_what_it_serves() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let (bystander, fetch, reader) = bystander_first(&mut graph);
    let mut part = graph.export_obligations().remove(0);
    assert_eq!(part.node, fetch);
    part.phase = Phase::Ready;
    part.next_attempt = 1;
    part.waiters = vec![bystander, reader];
    part.request = Some(1);
    part.result = Some(5);
    graph
        .hydrate_obligations(stamp(1), vec![part])
        .expect("hydrate");
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.commands(), []);
    assert_eq!(graph.peek(reader), Ok(Some(&5)));
    assert_eq!(graph.export_obligations()[0].waiters, [reader]);
}

/// A graph whose only reader of `fetch` is lazy, read once so attempt 0 runs.
fn lazily_read() -> (Graph<u64, i64>, NodeId, NodeId) {
    let mut graph: Graph<u64, i64> = Graph::new();
    let query = graph.add_input(1).expect("query");
    let fetch = graph
        .add(Signal::request(AsyncPolicy::once(), move |reads| {
            Ok(*reads.get(query)?)
        }))
        .expect("fetch");
    let lazy = Signal::derive(move |reads| Ok(shown(reads.serving(fetch)?))).lazy();
    let lazy = graph.add(lazy).expect("lazy");
    (graph, fetch, lazy)
}

#[test]
fn demand_transferred_before_handoff_starts_only_after_a_local_read() {
    let (mut g, _, reader) = lazily_read();
    g.get(reader, &serial()).unwrap();
    let pending = g.export_obligations();
    assert_eq!(pending[0].phase, Phase::Idle);
    assert_eq!(pending[0].next_attempt, 0);
    assert_eq!(pending[0].waiters, [reader]);
    let (mut target, _, reader) = lazily_read();
    target.hydrate_obligations(stamp(1), pending).unwrap();
    assert_eq!(target.get(reader, &serial()), Ok(Some(&-1)));
    let report = target.settle_eager(&serial()).unwrap();
    assert!(
        matches!(report.commands(), [Command::Start { attempt, request: 1, .. }] if attempt.get() == 0)
    );
    assert!(target
        .settle_eager(&serial())
        .unwrap()
        .commands()
        .is_empty());
}

#[test]
fn restored_lazy_waiter_keeps_the_attempt_only_if_read_before_the_settlement() {
    let (mut graph, fetch, lazy) = lazily_read();
    graph.get(lazy, &serial()).expect("read");
    let report = graph.settle_eager(&serial()).expect("start");
    let start = Command::Start {
        token: crate::issued(report.commands(), fetch, 0),
        node: fetch,
        attempt: AttemptId::new(0),
        request: 1,
    };
    assert_eq!(report.commands(), [start]);
    let parts = graph.export_obligations();

    // Never read again: its last evaluation read nothing, so it waits on nothing.
    let (mut rebuilt, _, _) = lazily_read();
    rebuilt
        .hydrate_obligations(stamp(1), parts.clone())
        .expect("hydrate");
    let report = rebuilt.settle_eager(&serial()).expect("settle");
    let cancel = Command::Cancel {
        node: fetch,
        attempt: AttemptId::new(0),
    };
    assert_eq!(report.commands(), [cancel]);
    assert_eq!(rebuilt.export_obligations()[0].phase, Phase::Cancelled);

    // Read before the settlement: it still waits, and the attempt runs on.
    let (mut rebuilt, _, _) = lazily_read();
    rebuilt
        .hydrate_obligations(stamp(1), parts.clone())
        .expect("hydrate");
    assert_eq!(rebuilt.get(lazy, &serial()), Ok(Some(&-1)));
    assert_eq!(
        rebuilt.settle_eager(&serial()).expect("settle").commands(),
        []
    );
    assert_eq!(rebuilt.export_obligations(), parts);
}

#[test]
fn hydrated_attempt_counter_keeps_room_for_every_later_start() {
    let mut f = Fetch::new(patient(), 1);
    f.complete(0, Completion::Failed).expect("backoff");
    let mut part = f.obligation();
    let mut target = Fetch::new(patient(), 1);
    let ceiling = u64::MAX / 2;
    for next in [u64::MAX, u64::MAX - 1, ceiling + 1] {
        part.next_attempt = next;
        assert_eq!(
            target.hydrate(vec![part.clone()]),
            Err(Error::InvalidRecord { node: f.fetch })
        );
    }
    part.next_attempt = ceiling;
    assert_eq!(target.hydrate(vec![part]), Ok(vec![]));
    assert_eq!(target.at(1), [target.start(ceiling, 1)]);
    assert_eq!(target.obligation().next_attempt, ceiling + 1);
    assert_eq!(target.set(target.query, 2), []);
    assert_eq!(
        target.complete(ceiling, Completion::Succeeded(5)),
        Ok(vec![target.start(ceiling + 1, 2)])
    );
}
