//! Request pacing must compose with demand, freshness and publication.
mod lazy_wakes;
mod lifecycle;

use crate::{issued, serial, shown, stamp, Fetch};
use worth_signal::{
    AsyncPolicy, Backoff, Batch, Command, Completion, Error, Graph, NodeId, Phase, RetryLimit,
    RetryPolicy, Serving, Signal, Supersede, Temporal, Tick, TickSpan,
};

type TestGraph = Graph<u64, i64>;

fn span(n: u64) -> TickSpan {
    TickSpan::new(n).unwrap()
}

fn settle(g: &mut TestGraph) -> Vec<Command<i64>> {
    g.settle_eager(&serial()).unwrap().commands().to_vec()
}

fn tick(g: &mut TestGraph, seq: u64, now: u64, edits: &[(NodeId, i64)]) -> Vec<Command<i64>> {
    let mut b = Batch::new();
    b.advance_clock(Tick::new(now));
    for &(id, v) in edits {
        b.set(id, v);
    }
    g.commit(stamp(seq), b).unwrap();
    settle(g)
}

fn paced(policy: AsyncPolicy, delay: u64) -> (TestGraph, NodeId, NodeId, NodeId) {
    let mut g = Graph::new();
    let q = g.add_input(1).unwrap();
    let n = g
        .add(Signal::request(policy, move |r| Ok(*r.get(q)?)).pace(Temporal::Debounce(span(delay))))
        .unwrap();
    let reader = g
        .add(Signal::derive(move |r| Ok(shown(r.serving(n)?))))
        .unwrap();
    (g, q, n, reader)
}

#[test]
fn serialized_work_finishes_on_either_side_of_the_quiet_window() {
    for early in [false, true] {
        let policy = AsyncPolicy {
            supersede: Supersede::AfterCurrent,
            ..AsyncPolicy::once()
        };
        let (mut g, q, n, reader) = paced(policy, 1);
        settle(&mut g);
        let start = tick(&mut g, 1, 1, &[]);
        assert!(tick(&mut g, 2, 2, &[(q, 2)]).is_empty());
        if !early {
            assert!(tick(&mut g, 3, 3, &[]).is_empty());
        }
        let mut reply = Batch::new();
        reply.complete(n, issued(&start, n, 0), Completion::Succeeded(9));
        g.commit(stamp(4), reply).unwrap();
        let mut next = settle(&mut g);
        assert_eq!(g.peek(reader), Ok(Some(&-1)));
        if early {
            assert!(next.is_empty());
            assert_eq!(g.next_wake(), Some(Tick::new(3)));
            next = tick(&mut g, 5, 3, &[]);
        }
        assert!(
            matches!(next.as_slice(), [Command::Start { request: 2, attempt, .. }] if attempt.get() == 1)
        );
    }
}

#[test]
fn paced_revalidation_keeps_stale_only_until_the_original_expiry() {
    let policy = AsyncPolicy {
        stale_while_revalidate: Some(span(4)),
        ..AsyncPolicy::once()
    };
    let (mut g, q, n, reader) = paced(policy, 2);
    settle(&mut g);
    let start = tick(&mut g, 1, 2, &[]);
    let mut reply = Batch::new();
    reply.complete(n, issued(&start, n, 0), Completion::Succeeded(42));
    g.commit(stamp(2), reply).unwrap();
    settle(&mut g);
    for (seq, now) in [(3, 3), (4, 4)] {
        assert!(tick(&mut g, seq, now, &[(q, seq as i64)]).is_empty());
        assert_eq!(g.serving(n), Ok(Serving::StaleWhileRevalidating(&42)));
        assert_eq!(g.peek(reader), Ok(Some(&1042)));
    }
    assert!(matches!(
        tick(&mut g, 5, 6, &[]).as_slice(),
        [Command::Start { request: 4, .. }]
    ));
    assert_eq!(g.next_wake(), Some(Tick::new(7)));
    tick(&mut g, 6, 7, &[]);
    assert_eq!(g.peek(reader), Ok(Some(&-1)));
}

#[test]
fn restored_ready_result_must_match_the_current_paced_request() {
    let (mut g, q, n, reader) = paced(AsyncPolicy::once(), 1);
    settle(&mut g);
    let start = tick(&mut g, 1, 1, &[]);
    let mut reply = Batch::new();
    reply.complete(n, issued(&start, n, 0), Completion::Succeeded(42));
    g.commit(stamp(2), reply).unwrap();
    settle(&mut g);
    let old = g.export_obligations();
    tick(&mut g, 3, 2, &[(q, 2)]);
    tick(&mut g, 4, 3, &[]);
    g.hydrate_obligations(stamp(5), old).unwrap();
    assert!(settle(&mut g).is_empty());
    assert_eq!(g.peek(reader), Ok(Some(&-1)));
    assert_eq!(g.next_wake(), Some(Tick::new(4)));
    let next = tick(&mut g, 6, 4, &[]);
    assert!(matches!(
        next.as_slice(),
        [Command::Start { request: 2, .. }]
    ));
}

#[test]
fn an_overdue_restored_retry_cannot_run_before_initial_debounce() {
    let policy = AsyncPolicy {
        retry: RetryPolicy {
            limit: RetryLimit::WhileDemanded,
            backoff: Backoff::Fixed(span(1)),
        },
        ..AsyncPolicy::once()
    };
    let (mut g, q, _, reader) = paced(policy, 10);
    let mut part = g.export_obligations().remove(0);
    part.request = Some(1);
    part.phase = Phase::Backoff {
        failed: 1,
        retry_at: Tick::new(5),
    };
    part.next_attempt = 1;
    part.waiters = vec![reader];
    let mut b = Batch::new();
    b.set(q, 2).advance_clock(Tick::new(10));
    g.commit(stamp(1), b).unwrap();
    g.hydrate_obligations(stamp(2), vec![part]).unwrap();
    assert!(settle(&mut g).is_empty());
    assert_eq!(g.next_wake(), Some(Tick::new(20)));
    assert!(matches!(
        tick(&mut g, 3, 20, &[]).as_slice(),
        [Command::Start { request: 2, .. }]
    ));
}

#[test]
fn predicate_only_edits_leave_the_quiet_window_and_running_attempt_alone() {
    let mut g = Graph::new();
    let count = g.add_input(1).unwrap();
    let n = g
        .add(
            Signal::request(AsyncPolicy::once(), |_| Ok(7))
                .when(count, |c| *c > 0)
                .pace(Temporal::Debounce(span(5))),
        )
        .unwrap();
    g.add(Signal::derive(move |r| Ok(*r.get(n)?))).unwrap();
    settle(&mut g);
    tick(&mut g, 1, 3, &[(count, 2)]);
    assert_eq!(g.next_wake(), Some(Tick::new(5)));
    let start = tick(&mut g, 2, 5, &[]);
    assert!(tick(&mut g, 3, 6, &[(count, 3)]).is_empty());
    assert_eq!(g.next_wake(), None);
    assert!(
        matches!(g.explain(n).unwrap().readings.as_slice(),[worth_signal::Reading::Node{seen,now,..}] if seen==now)
    );
    let mut reply = Batch::new();
    reply.complete(n, issued(&start, n, 0), Completion::Succeeded(42));
    g.commit(stamp(4), reply).unwrap();
    settle(&mut g);
    assert_eq!(g.serving(n), Ok(Serving::Ready(&42)));
}

#[test]
fn a_returning_reader_does_not_see_an_expired_stale_value() {
    let mut f = Fetch::new(
        AsyncPolicy {
            stale_while_revalidate: Some(span(3)),
            ..AsyncPolicy::once()
        },
        1,
    );
    f.complete(0, Completion::Succeeded(42)).unwrap();
    f.set(f.query, 2);
    assert_eq!(f.shown(0), 1042);
    f.set(f.flags[0], 0);
    assert_eq!(f.graph.next_wake(), None);
    f.at(10);
    let returning = f.set(f.flags[0], 1);
    assert_eq!(f.shown(0), -1);
    assert_eq!(f.graph.serving(f.fetch), Ok(Serving::Loading));
    assert_eq!(f.graph.peek(f.fetch), Ok(None));

    let mut edit = Batch::new();
    edit.complete(
        f.fetch,
        issued(&returning, f.fetch, 2),
        Completion::Succeeded(42),
    )
    .set(f.query, 3);
    f.graph.commit(stamp(6), edit).unwrap();
    let report = f.graph.settle_eager(&serial()).unwrap();
    assert!(report.changed().contains(&f.fetch));
    assert_eq!(
        f.graph.serving(f.fetch),
        Ok(Serving::StaleWhileRevalidating(&42))
    );
    assert_eq!(f.shown(0), 1042);
    assert_eq!(f.graph.next_wake(), Some(Tick::new(13)));
}

#[test]
fn history_retains_the_previous_publication_while_an_input_is_pending() {
    let mut f = Fetch::declare(AsyncPolicy::once(), 0);
    let fetch = f.fetch;
    let h = f
        .graph
        .add(Signal::history(move |r, prev| {
            Ok(*r.get(fetch)? + prev.copied().unwrap_or(0))
        }))
        .unwrap();
    f.settle();
    f.complete(0, Completion::Succeeded(5)).unwrap();
    assert_eq!(f.graph.peek(h), Ok(Some(&5)));
    f.set(f.query, 2);
    assert_eq!(f.graph.peek(h), Ok(None));
    f.complete(1, Completion::Succeeded(7)).unwrap();
    assert_eq!(f.graph.peek(h), Ok(Some(&12)));
}

#[test]
fn intermediate_formulas_cannot_turn_a_held_value_into_a_fresh_request() {
    let mut g = Graph::new();
    let i = g.add_input(1).unwrap();
    let a = g
        .add(Signal::derive(|_| Ok(5)).when(i, |x| *x == 1))
        .unwrap();
    let b = g.add(Signal::derive(move |r| Ok(*r.get(a)?))).unwrap();
    let n = g
        .add(Signal::request(
            AsyncPolicy::once(),
            move |r| Ok(*r.get(b)?),
        ))
        .unwrap();
    g.add(Signal::derive(move |r| Ok(*r.get(n)?))).unwrap();
    assert!(matches!(
        settle(&mut g).as_slice(),
        [Command::Start { request: 5, .. }]
    ));
    assert!(matches!(
        tick(&mut g, 1, 1, &[(i, 0)]).as_slice(),
        [Command::Cancel { .. }]
    ));
    assert_eq!(g.peek(b), Ok(Some(&5)));
    assert_eq!(g.serving(b), Ok(Serving::Loading));
    assert!(matches!(
        tick(&mut g, 2, 2, &[(i, 1)]).as_slice(),
        [Command::Start { request: 5, .. }]
    ));
}

#[test]
fn a_removed_body_input_refuses_settlement_even_before_debounce_fires() {
    let mut g = Graph::new();
    let i = g.add_input(1).unwrap();
    let n = g
        .add(Signal::derive(move |r| Ok(*r.get(i)?)).pace(Temporal::Debounce(span(1))))
        .unwrap();
    settle(&mut g);
    tick(&mut g, 1, 1, &[]);
    assert_eq!(g.peek(n), Ok(Some(&1)));
    let mut batch = Batch::new();
    batch.remove(i);
    g.commit(stamp(2), batch).unwrap();
    assert!(matches!(g.settle_eager(&serial()),Err(Error::UnknownNode{node}) if node==i));
    assert_eq!(g.is_current(n), Ok(false));
}

#[test]
fn a_predicate_operand_also_read_in_the_body_still_restarts_debounce() {
    let mut g = Graph::new();
    let count = g.add_input(1).unwrap();
    let n = g
        .add(
            Signal::derive(move |r| Ok(*r.get(count)?))
                .when(count, |n| *n > 0)
                .pace(Temporal::Debounce(span(5))),
        )
        .unwrap();
    settle(&mut g);
    tick(&mut g, 1, 3, &[(count, 2)]);
    assert_eq!(g.next_wake(), Some(Tick::new(8)));
    tick(&mut g, 2, 5, &[]);
    assert_eq!(g.peek(n), Ok(None));
    tick(&mut g, 3, 8, &[]);
    assert_eq!(g.peek(n), Ok(Some(&2)));
}

#[test]
fn a_held_input_does_not_advance_history_or_let_a_relay_assert_readiness() {
    let mut g = Graph::new();
    let open = g.add_input(1).unwrap();
    let count = g.add_input(1).unwrap();
    let a = g
        .add(Signal::derive(|_| Ok(5)).when(open, |x| *x > 0))
        .unwrap();
    let h = g
        .add(Signal::history(move |r, prev| {
            Ok(*r.get(a)? + prev.copied().unwrap_or(0))
        }))
        .unwrap();
    let relay = g
        .add(
            Signal::derive(move |r| Ok(*r.get(a)?))
                .when(count, |n| *n > 0)
                .pace(Temporal::Debounce(span(1))),
        )
        .unwrap();
    settle(&mut g);
    tick(&mut g, 1, 1, &[]);
    tick(&mut g, 2, 2, &[(open, 0)]);
    tick(&mut g, 3, 3, &[]);
    assert_eq!(g.serving(relay), Ok(Serving::Loading));
    tick(&mut g, 4, 4, &[(count, 2)]);
    assert_eq!(g.serving(relay), Ok(Serving::Loading));
    tick(&mut g, 5, 5, &[(open, 1)]);
    assert_eq!(g.peek(h), Ok(Some(&10)));
}
