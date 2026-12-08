//! The six temporal combinators as pure decisions over explicit ticks, and
//! gated nodes in a graph driven only by the clock it is handed.

use worth_signal::{
    Batch, Condition, FreshNode, Gate, Graph, MissedTicks, NodeId, Temporal, TemporalState, Tick,
    TickSpan,
};

use crate::{serial, stamp};

fn span(ticks: u64) -> TickSpan {
    TickSpan::new(ticks).expect("positive span")
}

/// The gate at each `(tick, inputs changed)` ask, threading the state.
fn drive(temporal: Temporal, asks: &[(u64, bool)]) -> Vec<Gate> {
    let mut state = TemporalState::default();
    asks.iter()
        .map(|(now, changed)| {
            let decision = temporal.decide(state, *changed, Tick::new(*now));
            state = decision.state();
            decision.gate()
        })
        .collect()
}

fn deferred(until: u64) -> Gate {
    Gate::Deferred {
        until: Tick::new(until),
    }
}

#[test]
fn after_and_trailing_throttle_wait_from_the_first_pending_change() {
    let asks = [(0, true), (3, true), (5, false), (6, false), (8, true)];
    let expected = [
        deferred(5),
        deferred(5),
        Gate::Eligible,
        Gate::Suppressed,
        deferred(13),
    ];
    assert_eq!(drive(Temporal::After(span(5)), &asks), expected);
    let trailing = Temporal::Throttle {
        window: span(5),
        leading: false,
    };
    assert_eq!(drive(trailing, &asks), expected);
}

#[test]
fn at_or_after_holds_everything_until_its_tick_then_passes_changes() {
    let asks = [(0, true), (19, true), (20, false), (21, true), (22, false)];
    let expected = [
        deferred(20),
        deferred(20),
        Gate::Eligible,
        Gate::Eligible,
        Gate::Suppressed,
    ];
    assert_eq!(drive(Temporal::AtOrAfter(Tick::new(20)), &asks), expected);
}

#[test]
fn debounce_restarts_its_quiet_wait_on_every_change() {
    let asks = [(0, true), (3, true), (7, true), (12, false), (13, false)];
    let expected = [
        deferred(5),
        deferred(8),
        deferred(12),
        Gate::Eligible,
        Gate::Suppressed,
    ];
    assert_eq!(drive(Temporal::Debounce(span(5)), &asks), expected);
}

#[test]
fn leading_throttle_fires_at_once_then_at_most_once_per_window() {
    let asks = [(0, true), (3, true), (10, false), (11, false), (25, true)];
    let expected = [
        Gate::Eligible,
        deferred(10),
        Gate::Eligible,
        Gate::Suppressed,
        Gate::Eligible,
    ];
    assert_eq!(
        drive(
            Temporal::Throttle {
                window: span(10),
                leading: true
            },
            &asks
        ),
        expected
    );
}

#[test]
fn stale_after_refreshes_on_age_whether_or_not_inputs_changed() {
    let asks = [(0, false), (10, false), (15, true), (20, false)];
    let expected = [deferred(10), Gate::Eligible, deferred(20), Gate::Eligible];
    assert_eq!(drive(Temporal::StaleAfter(span(10)), &asks), expected);
}

#[test]
fn interval_missed_tick_policies_skip_exactly_their_periods() {
    let skipped_at_47 = |missed| {
        let interval = Temporal::Interval {
            period: span(10),
            missed,
        };
        let first = interval.decide(TemporalState::default(), false, Tick::new(0));
        let late = interval.decide(first.state(), false, Tick::new(47));
        (late.gate(), late.skipped(), late.wake())
    };
    assert_eq!(
        skipped_at_47(MissedTicks::CatchUpAll),
        (Gate::Eligible, 0, Some(Tick::new(20)))
    );
    assert_eq!(
        skipped_at_47(MissedTicks::SkipToLatest),
        (Gate::Eligible, 2, Some(Tick::new(40)))
    );
    assert_eq!(
        skipped_at_47(MissedTicks::CollapseToOne),
        (Gate::Eligible, 3, Some(Tick::new(50)))
    );
}

/// Commits `writes` with the clock at `now`.
fn tick(graph: &mut Graph<u64, i64>, seq: u64, now: u64, writes: &[(NodeId, i64)]) {
    let mut batch = Batch::new();
    for (input, value) in writes {
        batch.set(*input, *value);
    }
    batch.advance_clock(Tick::new(now));
    graph.commit(stamp(seq), batch).expect("commit");
    graph.settle_eager(&serial()).expect("settle");
}

#[test]
fn debounced_node_in_a_graph_settles_once_after_a_burst_goes_quiet() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let input = graph.add_input(1).expect("input");
    let quiet = graph
        .add(
            FreshNode::new(move |reads| Ok(*reads.get(input)?))
                .gated(Condition::Temporal(Temporal::Debounce(span(10)))),
        )
        .expect("quiet");
    graph.settle_eager(&serial()).expect("settle");
    assert_eq!(
        (graph.peek(quiet).expect("peek"), graph.next_wake()),
        (None, Some(Tick::new(10)))
    );
    tick(&mut graph, 1, 10, &[]);
    assert_eq!(graph.peek(quiet).expect("peek"), Some(&1));

    tick(&mut graph, 2, 12, &[(input, 2)]);
    tick(&mut graph, 3, 15, &[(input, 3)]);
    tick(&mut graph, 4, 24, &[]);
    assert_eq!(
        (graph.peek(quiet).expect("peek"), graph.next_wake()),
        (Some(&1), Some(Tick::new(25)))
    );
    tick(&mut graph, 5, 25, &[]);
    assert_eq!(
        (graph.peek(quiet).expect("peek"), graph.next_wake()),
        (Some(&3), None)
    );
}

#[test]
fn closed_when_gate_holds_the_output_and_ignores_other_inputs_until_it_opens() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let enabled = graph.add_input(1).expect("enabled");
    let value = graph.add_input(5).expect("value");
    let shown = FreshNode::new(move |reads| Ok(reads.get(value)? * 10));
    let shown = graph
        .add(shown.gated(Condition::When {
            node: enabled,
            holds: |flag| *flag == 1,
        }))
        .expect("shown");
    graph.settle_eager(&serial()).expect("settle");

    tick(&mut graph, 1, 0, &[(enabled, 0)]);
    assert!(graph.explain(shown).expect("explain").held);
    let mut batch = Batch::new();
    batch.set(value, 6);
    assert!(graph
        .commit(stamp(2), batch)
        .expect("commit")
        .entered()
        .is_empty());
    assert_eq!(graph.peek(shown).expect("peek"), Some(&50));

    tick(&mut graph, 3, 0, &[(enabled, 1)]);
    assert_eq!(graph.peek(shown).expect("peek"), Some(&60));
    assert!(!graph.explain(shown).expect("explain").held);
}
