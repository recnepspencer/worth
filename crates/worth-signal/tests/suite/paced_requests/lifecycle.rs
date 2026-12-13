//! Lifecycle boundaries between a batch, settlement and driver handoff.

use super::{paced, settle, span, tick};
use crate::{issued, serial, stamp, Cell, CellGraph, Fetch, Table};
use worth_exec::{CancellationSource, ExecutionBudget, ExecutionRequestPolicy, Work};
use worth_signal::{
    AsyncPolicy, Batch, Command, Completion, Graph, Phase, Serving, Signal, Supersede, Temporal,
    Tick,
};

fn serialized() -> AsyncPolicy {
    AsyncPolicy {
        supersede: Supersede::AfterCurrent,
        stale_while_revalidate: Some(span(7)),
        ..AsyncPolicy::once()
    }
}

#[test]
fn a_completion_and_new_edit_defer_the_rerun_before_issuing_an_attempt() {
    for outcome in [Completion::Succeeded(42), Completion::Failed] {
        let (mut g, q, n, _) = paced(serialized(), 2);
        settle(&mut g);
        let first = tick(&mut g, 1, 2, &[]);
        assert!(tick(&mut g, 2, 3, &[(q, 2)]).is_empty());
        assert!(tick(&mut g, 3, 5, &[]).is_empty());
        assert!(g.export_obligations()[0].rerun);

        let success = matches!(outcome, Completion::Succeeded(_));
        let mut batch = Batch::new();
        batch
            .advance_clock(Tick::new(6))
            .complete(n, issued(&first, n, 0), outcome)
            .set(q, 3);
        g.commit(stamp(4), batch).unwrap();
        let completed = g.export_obligations().remove(0);
        assert_eq!(completed.next_attempt, 1);
        assert_eq!(
            completed.phase,
            if success {
                Phase::Ready
            } else {
                Phase::Cancelled
            }
        );
        assert_eq!(settle(&mut g), []);
        assert_eq!(g.export_obligations()[0].next_attempt, 1);
        assert_eq!(g.next_wake(), Some(Tick::new(8)));
        assert_eq!(
            g.serving(n),
            Ok(if success {
                Serving::StaleWhileRevalidating(&42)
            } else {
                Serving::Loading
            })
        );
        let next = tick(&mut g, 5, 8, &[]);
        let [Command::Start {
            request: 3, token, ..
        }] = next.as_slice()
        else {
            panic!("expected just the newest request, got {next:?}")
        };
        assert_eq!(issued(&next, n, 1), *token);
        let mut reply = Batch::new();
        reply.complete(n, token.clone(), Completion::Succeeded(77));
        g.commit(stamp(6), reply).unwrap();
        assert_eq!(settle(&mut g), []);
        assert_eq!(g.serving(n), Ok(Serving::Ready(&77)));
    }
}

#[test]
fn a_reader_joining_during_throttle_starts_at_the_first_open_window() {
    let mut g = Graph::new();
    let q = g.add_input(1).unwrap();
    let n = g
        .add(
            Signal::request(AsyncPolicy::once(), move |r| Ok(*r.get(q)?)).pace(
                Temporal::Throttle {
                    window: span(5),
                    leading: true,
                },
            ),
        )
        .unwrap();
    assert_eq!(settle(&mut g), []);
    assert_eq!(tick(&mut g, 1, 1, &[(q, 2)]), []);
    assert_eq!(g.next_wake(), None);
    let reader = g.add(Signal::derive(move |r| Ok(*r.get(n)?))).unwrap();
    assert_eq!(settle(&mut g), []);
    let before = g.export_obligations().remove(0);
    assert_eq!(before.phase, Phase::Idle);
    assert_eq!(before.waiters, [reader]);
    assert_eq!(g.next_wake(), Some(Tick::new(5)));
    let first = tick(&mut g, 2, 5, &[]);
    assert!(
        matches!(first.as_slice(), [Command::Start { request: 2, attempt, .. }] if attempt.get() == 0)
    );
    assert_eq!(g.next_wake(), None);
}

#[test]
fn the_last_settled_stale_value_keeps_its_own_expiry_until_replaced() {
    for now in [2, 3, 4] {
        let mut f = Fetch::new(
            AsyncPolicy {
                stale_while_revalidate: Some(span(3)),
                ..AsyncPolicy::once()
            },
            1,
        );
        f.complete(0, Completion::Succeeded(42)).unwrap();
        let start = f.set(f.query, 2);
        let n = f.fetch;
        assert_eq!(f.graph.serving(n), Ok(Serving::StaleWhileRevalidating(&42)));
        let mut reply = Batch::new();
        reply.advance_clock(Tick::new(now)).complete(
            n,
            issued(&start, n, 1),
            Completion::Succeeded(43),
        );
        f.graph.commit(stamp(3), reply).unwrap();
        if now < 3 {
            assert_eq!(f.graph.serving(n), Ok(Serving::StaleWhileRevalidating(&42)));
            assert_eq!(f.graph.peek(n), Ok(Some(&42)));
        } else {
            assert_eq!(f.graph.serving(n), Ok(Serving::Loading));
            assert_eq!(f.graph.peek(n), Ok(None));
        }
        assert_eq!(f.settle(), []);
        assert_eq!(f.graph.serving(n), Ok(Serving::Ready(&43)));
        assert_eq!(f.shown(0), 43);
    }
}

#[test]
fn removing_a_producer_relinks_to_the_snapshot_without_cancelling_serial_work() {
    let mut g = CellGraph::new();
    let mut rows = Table::new(&mut g);
    let source = rows.source;
    rows.put(1, 20);
    rows.commit(&mut g, 1).unwrap();
    let producer = g
        .add(
            Signal::derive(|_| Ok(10))
                .produces(source, 1, |v, stamp| Some(Cell { value: *v, stamp })),
        )
        .unwrap();
    let n = g
        .add(
            Signal::<u64, i64, Cell>::request(serialized(), move |r| {
                Ok(r.row(source, &1)?.map_or(0, |row| row.value))
            })
            .pace(Temporal::Debounce(span(2))),
        )
        .unwrap();
    g.add(Signal::derive(move |r| Ok(*r.get(n)?))).unwrap();
    g.settle_eager(&serial()).unwrap();
    let mut due = Batch::new();
    due.advance_clock(Tick::new(2));
    g.commit(stamp(2), due).unwrap();
    let first = g.settle_eager(&serial()).unwrap();
    assert!(matches!(
        first.commands(),
        [Command::Start { request: 10, .. }]
    ));
    let mut edit = Batch::new();
    edit.remove(producer).advance_clock(Tick::new(3));
    g.commit(stamp(3), edit).unwrap();
    assert_eq!(g.settle_eager(&serial()).unwrap().commands(), []);
    assert_eq!(g.next_wake(), Some(Tick::new(5)));
    let mut due = Batch::new();
    due.advance_clock(Tick::new(5));
    g.commit(stamp(4), due).unwrap();
    assert_eq!(g.settle_eager(&serial()).unwrap().commands(), []);
    let mut reply = Batch::new();
    reply.complete(n, issued(first.commands(), n, 0), Completion::Succeeded(42));
    g.commit(stamp(5), reply).unwrap();
    let next = g.settle_eager(&serial()).unwrap();
    assert!(matches!(
        next.commands(),
        [Command::Start { request: 20, .. }]
    ));
    assert_eq!(g.serving(n), Ok(Serving::StaleWhileRevalidating(&42)));
    assert_eq!(g.next_wake(), Some(Tick::new(10)));
}

#[test]
fn removing_the_last_lazy_reader_disarms_the_timeout_of_a_dirty_request() {
    let mut g = super::TestGraph::new();
    let query = g.add_input(1).unwrap();
    let policy = AsyncPolicy {
        timeout: Some(span(7)),
        ..AsyncPolicy::once()
    };
    let request = g
        .add(Signal::request(policy, move |r| Ok(*r.get(query)?)).lazy())
        .unwrap();
    let reader = g
        .add(Signal::derive(move |r| Ok(*r.get(request)?)).lazy())
        .unwrap();
    assert_eq!(g.get(reader, &serial()), Ok(None));
    assert_eq!(g.next_wake(), Some(Tick::new(7)));

    let mut edit = Batch::new();
    edit.set(query, 2).remove(reader);
    g.commit(stamp(1), edit).unwrap();
    assert_eq!(settle(&mut g), []);
    let obligation = g.export_obligations().remove(0);
    assert_eq!(obligation.phase, Phase::Cancelled);
    assert_eq!(obligation.next_attempt, 0);
    assert!(obligation.waiters.is_empty());
    assert_eq!(g.is_current(request), Ok(false));
    assert_eq!(g.next_wake(), None);
}

#[test]
fn a_lazy_request_with_unconfirmed_demand_starts_with_the_latest_input() {
    let mut g = super::TestGraph::new();
    let q = g.add_input(1).unwrap();
    let eager = g.add(Signal::derive(move |r| Ok(*r.get(q)?))).unwrap();
    let request = g
        .add(Signal::request(AsyncPolicy::once(), move |r| Ok(*r.get(q)?)).lazy())
        .unwrap();
    let reader = g
        .add(Signal::derive(move |r| Ok(*r.get(request)?)).lazy())
        .unwrap();

    let unread = g
        .add(Signal::request(AsyncPolicy::once(), move |r| Ok(*r.get(q)?)).lazy())
        .unwrap();
    assert_eq!(g.get(unread, &serial()), Ok(None));
    assert_eq!(g.get(reader, &serial()), Ok(None));
    assert_eq!(g.is_current(eager), Ok(false));
    let mut edit = Batch::new();
    edit.set(q, 2);
    g.commit(stamp(1), edit).unwrap();

    // Stop before the lazy pull, before handoff, or run straight through.
    for units in [1, 2, 3] {
        let mut branch = g.clone();
        let work = Work::new(
            ExecutionRequestPolicy::Serial,
            ExecutionBudget::new(Some(units), None),
            CancellationSource::new().token(),
        );
        let result = branch.settle_eager(&work);
        let report = if units < 3 {
            assert!(matches!(result, Err(worth_signal::Error::Work(_))));
            assert_eq!(branch.export_obligations()[0].next_attempt, 0);
            branch.settle_eager(&serial()).unwrap()
        } else {
            result.unwrap()
        };
        assert!(matches!(
            report.commands(),
            [Command::Start { node, request: 2, attempt, .. }] if *node == request && attempt.get() == 0
        ));
        assert_eq!(branch.is_current(reader), Ok(false));
        assert_eq!(branch.is_current(unread), Ok(false));
    }
}

#[test]
fn lazy_rerun_is_rechecked_before_handoff_without_pulling_its_reader() {
    for outcome in [Completion::Succeeded(42), Completion::Failed] {
        let mut g = Graph::new();
        let query = g.add_input(1).unwrap();
        let request = g
            .add(
                Signal::request(serialized(), move |r| Ok(*r.get(query)?))
                    .pace(Temporal::Debounce(span(2)))
                    .lazy(),
            )
            .unwrap();
        let reader = g
            .add(Signal::derive(move |r| Ok(*r.get(request)?)).lazy())
            .unwrap();
        assert_eq!(g.get(reader, &serial()), Ok(None));
        let mut first = Vec::new();
        for now in [2, 3, 5] {
            let mut b = Batch::new();
            b.advance_clock(Tick::new(now));
            if now == 3 {
                b.set(query, 2);
            }
            g.commit(stamp(now), b).unwrap();
            assert_eq!(g.get(reader, &serial()), Ok(None));
            first.extend(settle(&mut g));
        }
        assert!(matches!(
            first.as_slice(),
            [Command::Start { request: 1, .. }]
        ));
        assert!(g.export_obligations()[0].rerun);

        let mut edit = Batch::new();
        edit.advance_clock(Tick::new(6))
            .complete(request, issued(&first, request, 0), outcome)
            .set(query, 3);
        g.commit(stamp(6), edit).unwrap();
        assert_eq!(settle(&mut g), []);
        assert_eq!(g.is_current(reader), Ok(false));
        assert_eq!(g.next_wake(), Some(Tick::new(8)));
        assert_eq!(tick(&mut g, 8, 8, &[]), []);
        g.get(reader, &serial()).unwrap();
        assert!(matches!(
            settle(&mut g).as_slice(),
            [Command::Start { request: 3, attempt, .. }] if attempt.get() == 1
        ));
    }
}

#[test]
fn extending_stale_expiry_does_not_publish_or_advance_history() {
    let mut f = Fetch::declare(
        AsyncPolicy {
            stale_while_revalidate: Some(span(10)),
            ..AsyncPolicy::once()
        },
        0,
    );
    let n = f.fetch;
    let history = f
        .graph
        .add(Signal::history(move |r, prev| {
            r.serving(n)?;
            Ok(prev.copied().unwrap_or(0) + 1)
        }))
        .unwrap();
    f.settle();
    f.complete(0, Completion::Succeeded(42)).unwrap();
    let second = f.set(f.query, 2);
    assert_eq!(f.graph.serving(n), Ok(Serving::StaleWhileRevalidating(&42)));
    assert_eq!(f.graph.next_wake(), Some(Tick::new(10)));
    assert_eq!(f.graph.peek(history), Ok(Some(&3)));

    let mut edit = Batch::new();
    edit.advance_clock(Tick::new(5))
        .complete(n, issued(&second, n, 1), Completion::Succeeded(42))
        .set(f.query, 3);
    f.graph.commit(stamp(3), edit).unwrap();
    let report = f.graph.settle_eager(&serial()).unwrap();
    assert_eq!(report.changed(), []);
    assert_eq!(report.evaluated(), 1);
    assert_eq!(f.graph.peek(history), Ok(Some(&3)));
    assert_eq!(f.graph.next_wake(), Some(Tick::new(15)));
    tick(&mut f.graph, 4, 10, &[]);
    assert_eq!(f.graph.serving(n), Ok(Serving::StaleWhileRevalidating(&42)));
    assert_eq!(f.graph.peek(history), Ok(Some(&3)));
    tick(&mut f.graph, 5, 15, &[]);
    assert_eq!(f.graph.serving(n), Ok(Serving::Loading));
    assert_eq!(f.graph.peek(history), Ok(Some(&4)));
}
