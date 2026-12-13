//! Consuming a lazy gate must leave the next obligation wake indexed.

use super::{settle, span, tick, TestGraph};
use crate::{issued, serial, stamp};
use worth_signal::{
    AsyncPolicy, Batch, Command, Completion, CompletionToken, MissedTicks, NodeId, Serving, Signal,
    Supersede, Temporal, Tick,
};

fn interval() -> Temporal {
    Temporal::Interval {
        period: span(2),
        missed: MissedTicks::CollapseToOne,
    }
}

fn running(pace: Temporal) -> (TestGraph, NodeId, NodeId, NodeId, CompletionToken) {
    let mut g = TestGraph::new();
    let q = g.add_input(1).unwrap();
    let policy = AsyncPolicy {
        timeout: Some(span(7)),
        stale_while_revalidate: Some(span(5)),
        supersede: Supersede::AfterCurrent,
        ..AsyncPolicy::once()
    };
    let request = g
        .add(
            Signal::request(policy, move |r| Ok(*r.get(q)?))
                .pace(pace)
                .lazy(),
        )
        .unwrap();
    let reader = g
        .add(Signal::derive(move |r| Ok(*r.get(request)?)).lazy())
        .unwrap();
    g.get(reader, &serial()).unwrap();
    let mut due = Batch::new();
    due.advance_clock(Tick::new(2));
    g.commit(stamp(2), due).unwrap();
    g.get(reader, &serial()).unwrap();
    let token = issued(&settle(&mut g), request, 0);
    (g, q, request, reader, token)
}

#[test]
fn a_lazy_gate_before_timeout_preserves_the_running_deadline() {
    for pace in [
        interval(),
        Temporal::StaleAfter(span(2)),
        Temporal::Debounce(span(2)),
    ] {
        let (mut g, q, request, reader, _) = running(pace);
        let gate = if matches!(pace, Temporal::Debounce(_)) {
            assert_eq!(tick(&mut g, 3, 3, &[(q, 2)]), []);
            g.get(reader, &serial()).unwrap();
            assert_eq!(settle(&mut g), []);
            5
        } else {
            4
        };
        assert_eq!(g.next_wake(), Some(Tick::new(gate)));
        assert_eq!(tick(&mut g, gate, gate, &[]), []);
        assert_eq!(g.is_current(request), Ok(false));
        assert_eq!(g.next_wake(), Some(Tick::new(9)), "{pace:?}");
        let commands = tick(&mut g, 9, 9, &[]);
        assert!(
            matches!(commands.first(), Some(Command::Cancel { node, attempt })
            if *node == request && attempt.get() == 0),
            "{pace:?}: {commands:?}"
        );
    }
}

#[test]
fn a_lazy_poll_preserves_stale_expiry_then_timeout() {
    let (mut g, _, request, reader, token) = running(interval());
    let mut reply = Batch::new();
    reply
        .advance_clock(Tick::new(3))
        .complete(request, token, Completion::Succeeded(42));
    g.commit(stamp(3), reply).unwrap();
    assert_eq!(settle(&mut g), []);
    assert_eq!(tick(&mut g, 4, 4, &[]), []);
    g.get(reader, &serial()).unwrap();
    assert!(matches!(settle(&mut g).as_slice(), [Command::Start { .. }]));
    assert_eq!(g.serving(request), Ok(Serving::StaleWhileRevalidating(&42)));
    assert_eq!(g.next_wake(), Some(Tick::new(6)));
    assert_eq!(tick(&mut g, 6, 6, &[]), []);
    assert_eq!(g.is_current(request), Ok(false));
    assert_eq!(g.next_wake(), Some(Tick::new(9)));
    assert_eq!(tick(&mut g, 9, 9, &[]), []);
    assert_eq!(g.serving(request), Ok(Serving::Loading));
    assert_eq!(g.next_wake(), Some(Tick::new(11)));
    assert!(matches!(tick(&mut g, 11, 11, &[]).as_slice(),
        [Command::Cancel { attempt, .. }] if attempt.get() == 1));
}
