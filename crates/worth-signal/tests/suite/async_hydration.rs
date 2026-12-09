//! Hydrated obligations: only records some run of transitions reaches are
//! taken, and restored waiters end up waiting on exactly what their last
//! evaluation read, whether they settle before their async node, after it,
//! or, being lazy, not at all.

use std::num::NonZeroU32;

use worth_signal::{
    AsyncNode, AsyncPolicy, AttemptId, Backoff, Batch, Command, Completion, Error, FreshNode,
    Graph, NodeId, ObligationParts, Phase, RetryPolicy, Supersede, Tick, TickSpan,
};

use crate::{serial, shown, stamp, Fetch};

/// Three tries, finishing the running attempt before restarting.
fn patient() -> AsyncPolicy {
    AsyncPolicy {
        retry: RetryPolicy {
            max_attempts: NonZeroU32::new(3).expect("nonzero"),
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
        // A waiter on a record owed a start would wait forever.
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
    batch.complete(foreign, AttemptId::new(0), Completion::Failed);
    assert_eq!(
        target.commit(batch),
        Err(Error::UnknownNode { node: foreign })
    );
}

/// A node that never reads `fetch`, then `fetch`, then one reader of it.
fn bystander_first(graph: &mut Graph<u64, i64>) -> (NodeId, NodeId, NodeId) {
    let query = graph.add_input(1).expect("query");
    let bystander = graph
        .add(FreshNode::new(move |reads| Ok(*reads.get(query)?)))
        .expect("bystander");
    let fetch = graph
        .add(AsyncNode::new(AsyncPolicy::once(), move |reads| {
            Ok(*reads.get(query)?)
        }))
        .expect("fetch");
    let reader = graph
        .add(FreshNode::new(move |reads| {
            Ok(shown(reads.serving(fetch)?))
        }))
        .expect("reader");
    (bystander, fetch, reader)
}

#[test]
fn restored_waiter_settling_before_its_async_node_is_released_without_changing_what_it_serves() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let (bystander, fetch, reader) = bystander_first(&mut graph);
    let part = ObligationParts {
        node: fetch,
        phase: Phase::Ready,
        next_attempt: 1,
        waiters: vec![bystander, reader],
        request: Some(1),
        result: Some(5),
        stale_since: None,
        rerun: false,
    };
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
        .add(AsyncNode::new(AsyncPolicy::once(), move |reads| {
            Ok(*reads.get(query)?)
        }))
        .expect("fetch");
    let lazy = FreshNode::new(move |reads| Ok(shown(reads.serving(fetch)?))).lazy();
    let lazy = graph.add(lazy).expect("lazy");
    (graph, fetch, lazy)
}

#[test]
fn restored_lazy_waiter_keeps_the_attempt_only_if_read_before_the_settlement() {
    let (mut graph, fetch, lazy) = lazily_read();
    graph.get(lazy, &serial()).expect("read");
    let start = Command::Start {
        node: fetch,
        attempt: AttemptId::new(0),
        request: 1,
    };
    assert_eq!(
        graph.settle_eager(&serial()).expect("settle").commands(),
        [start]
    );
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
    let f = Fetch::new(patient(), 1);
    let running = |next: u64| {
        let mut part = f.obligation();
        let attempt = AttemptId::new(next - 1);
        (part.next_attempt, part.phase) = (
            next,
            Phase::Running {
                attempt,
                try_number: 1,
                deadline: None,
            },
        );
        part
    };
    let mut target = Fetch::new(patient(), 1);
    let ceiling = u64::MAX / 2;
    for next in [u64::MAX, u64::MAX - 1, ceiling + 1] {
        assert_eq!(
            target.hydrate(vec![running(next)]),
            Err(Error::InvalidRecord { node: f.fetch })
        );
    }
    assert_eq!(target.hydrate(vec![running(ceiling)]), Ok(vec![]));
    // A new request lets the running attempt finish, then starts the next.
    assert_eq!(target.set(target.query, 2), []);
    let next = target.start(ceiling, 2);
    assert_eq!(
        target.complete(ceiling - 1, Completion::Succeeded(5)),
        Ok(vec![next])
    );
    assert_eq!(target.obligation().next_attempt, ceiling + 1);
}
