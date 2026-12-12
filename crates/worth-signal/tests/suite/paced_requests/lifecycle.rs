//! Lifecycle boundaries between a batch, settlement and driver handoff.

use super::{paced, settle, span, tick};
use crate::{issued, serial, stamp, Cell, CellGraph, Fetch, Table};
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
fn a_completion_and_new_edit_retract_the_unsent_rerun() {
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
        assert_eq!(settle(&mut g), []);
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
