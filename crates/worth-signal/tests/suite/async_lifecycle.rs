//! One async node under its four policies: retry with backoff, timeout,
//! supersede and stale-while-revalidate, driven through commits and read
//! through a node of the same graph, then exported and hydrated back.

use std::num::NonZeroU32;

use worth_signal::{
    AsyncPolicy, Backoff, Batch, Completion, Error, Phase, RetryPolicy, Supersede, Tick, TickSpan,
};

use crate::Fetch;

fn span(ticks: u64) -> TickSpan {
    TickSpan::new(ticks).expect("positive span")
}

fn retry(tries: u32, backoff: Backoff) -> RetryPolicy {
    RetryPolicy {
        limit: worth_signal::RetryLimit::Attempts(NonZeroU32::new(tries).expect("nonzero")),
        backoff,
    }
}

const FAILED: Completion<i64> = Completion::Failed;

#[test]
fn failed_tries_back_off_exponentially_up_to_the_cap_then_fail() {
    let backoff = Backoff::Exponential {
        initial: span(2),
        cap: span(5),
    };
    let mut f = Fetch::new(
        AsyncPolicy {
            retry: retry(4, backoff),
            ..AsyncPolicy::once()
        },
        1,
    );
    assert_eq!(f.first, [f.start(0, 1)]);
    f.at(1);
    assert_eq!(f.complete(0, FAILED), Ok(vec![]));
    assert_eq!(f.graph.next_wake(), Some(Tick::new(3)));
    assert_eq!(f.at(2), []);
    assert_eq!(f.at(3), [f.start(1, 1)]);
    assert_eq!(f.complete(1, FAILED), Ok(vec![]));
    assert_eq!(f.graph.next_wake(), Some(Tick::new(7)));
    assert_eq!(f.at(7), [f.start(2, 1)]);
    assert_eq!(f.complete(2, FAILED), Ok(vec![]));
    assert_eq!(f.graph.next_wake(), Some(Tick::new(12)));
    assert_eq!(f.at(12), [f.start(3, 1)]);
    assert_eq!(f.shown(0), -1);
    assert_eq!(f.complete(3, FAILED), Ok(vec![]));
    assert_eq!(f.phase(), Phase::Failed { tries: 4 });
    assert_eq!((f.shown(0), f.graph.next_wake()), (-2, None));
    // A new request is loading again, not failed.
    assert_eq!(f.set(f.query, 2), [f.start(4, 2)]);
    assert_eq!(f.shown(0), -1);
}

#[test]
fn timed_out_attempt_is_cancelled_and_its_late_result_refused() {
    let policy = AsyncPolicy {
        retry: retry(2, Backoff::Fixed(span(1))),
        timeout: Some(span(5)),
        ..AsyncPolicy::once()
    };
    let mut f = Fetch::new(policy, 1);
    assert_eq!(f.at(4), []);
    assert_eq!(f.at(5), [f.cancel(0)]);
    assert_eq!(f.at(6), [f.start(1, 1)]);
    let late = Error::StaleAttempt {
        current: Some(1),
        presented: 0,
    };
    assert_eq!(f.complete(0, Completion::Succeeded(9)), Err(late));
    assert_eq!(f.shown(0), -1);
    assert_eq!(f.complete(1, Completion::Succeeded(42)), Ok(vec![]));
    assert_eq!((f.shown(0), f.phase()), (42, Phase::Ready));
}

#[test]
fn restart_supersedes_the_running_attempt_and_refuses_its_result_even_while_a_newer_runs() {
    let mut f = Fetch::new(AsyncPolicy::once(), 1);
    assert_eq!(f.set(f.query, 2), [f.cancel(0), f.start(1, 2)]);
    let superseded = Error::StaleAttempt {
        current: Some(1),
        presented: 0,
    };
    assert_eq!(f.complete(0, Completion::Succeeded(10)), Err(superseded));
    assert_eq!(f.complete(1, Completion::Succeeded(20)), Ok(vec![]));
    assert_eq!(f.shown(0), 20);
}

#[test]
fn after_current_lets_the_attempt_publish_stale_then_starts_over() {
    let policy = AsyncPolicy {
        supersede: Supersede::AfterCurrent,
        stale_while_revalidate: Some(span(10)),
        ..AsyncPolicy::once()
    };
    let mut f = Fetch::new(policy, 1);
    assert_eq!(f.set(f.query, 2), []);
    assert_eq!(
        f.complete(0, Completion::Succeeded(5)),
        Ok(vec![f.start(1, 2)])
    );
    assert_eq!(f.shown(0), 1005);
    assert_eq!(f.complete(1, Completion::Succeeded(6)), Ok(vec![]));
    assert_eq!(f.shown(0), 6);
}

#[test]
fn stale_value_is_served_only_within_the_revalidation_window() {
    let policy = AsyncPolicy {
        stale_while_revalidate: Some(span(3)),
        ..AsyncPolicy::once()
    };
    let mut f = Fetch::new(policy, 1);
    assert_eq!(f.complete(0, Completion::Succeeded(5)), Ok(vec![]));
    f.at(10);
    assert_eq!(f.set(f.query, 2), [f.start(1, 2)]);
    assert_eq!(
        (f.shown(0), f.graph.next_wake()),
        (1005, Some(Tick::new(13)))
    );
    f.at(12);
    assert_eq!(f.shown(0), 1005);
    f.at(13);
    assert_eq!(f.shown(0), -1);
    assert_eq!(f.complete(1, Completion::Succeeded(7)), Ok(vec![]));
    assert_eq!(f.shown(0), 7);
}

#[test]
fn invalidating_an_idle_obligation_changes_nothing_and_still_hydrates() {
    let mut f = Fetch::new(AsyncPolicy::once(), 0);
    assert_eq!(f.set(f.query, 2), []);
    let parts = f.graph.export_obligations();
    assert_eq!((parts[0].phase, parts[0].stale_since), (Phase::Idle, None));
    let mut rebuilt = Fetch::declare(AsyncPolicy::once(), 0);
    rebuilt.set(rebuilt.query, 2);
    assert_eq!(rebuilt.hydrate(parts.clone()), Ok(vec![]));
    assert_eq!(rebuilt.graph.export_obligations(), parts);
}

#[test]
fn exported_attempt_keeps_running_in_a_rebuilt_graph_until_its_result_arrives() {
    let policy = AsyncPolicy {
        timeout: Some(span(5)),
        ..AsyncPolicy::once()
    };
    let f = Fetch::new(policy, 2);
    let parts = f.graph.export_obligations();
    let mut rebuilt = Fetch::declare(policy, 2);
    assert_eq!(rebuilt.hydrate(parts.clone()), Ok(vec![]));
    assert_eq!(rebuilt.graph.export_obligations(), parts);
    rebuilt.tokens = f.tokens.clone();
    assert_eq!(rebuilt.complete(0, Completion::Succeeded(3)), Ok(vec![]));
    assert_eq!((rebuilt.shown(0), rebuilt.shown(1)), (3, 3));
    // A request the reads no longer make is superseded on the first
    // settle, whether the graph was rebuilt or has settled before.
    let mut moved = parts;
    moved[0].request = Some(99);
    for mut target in [Fetch::declare(policy, 2), Fetch::new(policy, 2)] {
        let actual = target.hydrate(moved.clone());
        assert_eq!(actual, Ok(vec![target.cancel(0), target.start(1, 1)]));
    }
}

#[test]
fn contradictory_or_foreign_obligation_records_are_refused_with_no_effect() {
    let f = Fetch::new(AsyncPolicy::once(), 1);
    let part = f.obligation();
    let mut target = Fetch::new(AsyncPolicy::once(), 1);
    let before = target.graph.export_obligations();
    let refused = |mutate: &dyn Fn(&mut worth_signal::ObligationParts<i64>)| {
        let mut part = part.clone();
        mutate(&mut part);
        part
    };
    let cases = [
        (
            vec![refused(&|p| p.waiters.clear())],
            Error::InvalidRecord { node: f.fetch },
        ),
        (
            vec![refused(&|p| p.waiters = vec![f.query])],
            Error::InvalidRecord { node: f.fetch },
        ),
        (
            vec![refused(&|p| p.request = None)],
            Error::InvalidRecord { node: f.fetch },
        ),
        (
            vec![refused(&|p| p.next_attempt = 0)],
            Error::InvalidRecord { node: f.fetch },
        ),
        (
            vec![refused(&|p| p.node = f.query)],
            Error::NotAsync { node: f.query },
        ),
        (
            vec![part.clone(), part.clone()],
            Error::DuplicateObligation { node: f.fetch },
        ),
    ];
    for (parts, error) in cases {
        assert_eq!(target.hydrate(parts), Err(error));
        assert_eq!(target.graph.export_obligations(), before);
    }
    let mut batch = Batch::new();
    batch.complete(f.query, f.tokens[&0].clone(), Completion::Succeeded(1));
    assert_eq!(target.commit(batch), Err(Error::NotAsync { node: f.query }));
}

#[test]
fn hydrated_waiter_that_no_longer_reads_the_node_is_released() {
    let parts = Fetch::new(AsyncPolicy::once(), 2)
        .graph
        .export_obligations();
    let mut live = Fetch::new(AsyncPolicy::once(), 2);
    assert_eq!(live.set(live.flags[1], 0), []);
    assert_eq!(live.hydrate(parts), Ok(vec![]));
    assert_eq!(live.obligation().waiters, [live.readers[0]]);
    assert_eq!(live.set(live.flags[0], 0), [live.cancel(0)]);
}

#[test]
fn failure_of_a_new_request_is_served_as_failed_and_only_a_newer_request_retries() {
    let mut f = Fetch::new(AsyncPolicy::once(), 2);
    assert_eq!(f.set(f.flags[1], 0), []);
    assert_eq!(f.complete(0, Completion::Succeeded(5)), Ok(vec![]));
    assert_eq!(f.set(f.query, 2), [f.start(1, 2)]);
    assert_eq!(f.complete(1, FAILED), Ok(vec![]));
    assert_eq!((f.phase(), f.shown(0)), (Phase::Failed { tries: 1 }, -2));
    // Joining a request that already failed starts nothing.
    assert_eq!(f.set(f.flags[1], 1), []);
    assert_eq!(f.shown(1), -2);
    assert_eq!(f.set(f.query, 3), [f.start(2, 3)]);
    // With nobody waiting, a newer request is owed a start on the next read.
    assert_eq!(f.set(f.flags[0], 0), []);
    assert_eq!(f.set(f.flags[1], 0), [f.cancel(2)]);
    assert_eq!(f.set(f.flags[1], 1), [f.start(3, 3)]);
    assert_eq!(f.complete(3, FAILED), Ok(vec![]));
    assert_eq!(f.set(f.flags[1], 0), []);
    assert_eq!(f.set(f.query, 4), []);
    assert_eq!(f.phase(), Phase::Cancelled);
    assert_eq!(f.set(f.flags[1], 1), [f.start(4, 4)]);
}

#[test]
fn a_lazy_reader_keeps_backoff_and_timeout_actionable_between_pulls() {
    use crate::{issued, serial, stamp};
    use worth_signal::{Command, Graph, Signal};
    let policy = AsyncPolicy {
        timeout: Some(span(5)),
        retry: retry(2, Backoff::Fixed(span(2))),
        ..AsyncPolicy::once()
    };
    let mut graph: Graph<u64, i64> = Graph::new();
    let request = graph
        .add(Signal::request(policy, |_| Ok(7)).lazy())
        .unwrap();
    let reader = graph
        .add(Signal::derive(move |r| Ok(*r.get(request)?)).lazy())
        .unwrap();
    graph.get(reader, &serial()).unwrap();
    let first = graph.settle_eager(&serial()).unwrap();
    let mut failure = Batch::new();
    failure.complete(request, issued(first.commands(), request, 0), FAILED);
    graph.commit(stamp(1), failure).unwrap();
    assert!(graph.settle_eager(&serial()).unwrap().commands().is_empty());
    assert_eq!(graph.next_wake(), Some(Tick::new(2)));
    let mut retry = Batch::new();
    retry.advance_clock(Tick::new(2));
    graph.commit(stamp(2), retry).unwrap();
    let next = graph.settle_eager(&serial()).unwrap();
    assert!(matches!(next.commands(), [Command::Start { attempt, .. }] if attempt.get() == 1));
    assert_eq!(graph.next_wake(), Some(Tick::new(7)));
    let mut timeout = Batch::new();
    timeout.advance_clock(Tick::new(7));
    graph.commit(stamp(3), timeout).unwrap();
    let last = graph.settle_eager(&serial()).unwrap();
    assert!(matches!(last.commands(), [Command::Cancel { attempt, .. }] if attempt.get() == 1));
    assert_eq!(graph.next_wake(), None);
    assert_eq!(graph.is_current(reader), Ok(false));
}

#[test]
fn a_serialized_rerun_losing_its_last_reader_never_takes_an_attempt_id() {
    for outcome in [Completion::Succeeded(42), FAILED] {
        let policy = AsyncPolicy {
            supersede: Supersede::AfterCurrent,
            ..AsyncPolicy::once()
        };
        let mut f = Fetch::new(policy, 1);
        assert_eq!(f.set(f.query, 2), []);
        let mut edit = Batch::new();
        edit.complete(f.fetch, f.tokens[&0].clone(), outcome)
            .set(f.flags[0], 0);
        assert_eq!(f.commit(edit), Ok(vec![]));
        assert_eq!(f.obligation().next_attempt, 1);
        assert_eq!(f.graph.next_wake(), None);
        assert_eq!(f.set(f.flags[0], 1), [f.start(1, 2)]);
    }
}
