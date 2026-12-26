//! Interactions between conditions, work and demand.
use crate::{issued, serial, stamp, Cell, CellGraph, Fetch, Seed, Table};
use worth_signal::{
    AsyncPolicy, Backoff, Batch, Command, Completion, Error, Graph, MissedTicks, NodeId, Phase,
    RetryLimit, RetryPolicy, Serving, Signal, Temporal, Tick, TickSpan,
};

fn span(n: u64) -> TickSpan {
    TickSpan::new(n).unwrap()
}

fn step(
    graph: &mut Graph<u64, i64>,
    seq: u64,
    now: u64,
    edits: &[(NodeId, i64)],
) -> Vec<Command<i64>> {
    let mut batch = Batch::new();
    for &(node, value) in edits {
        batch.set(node, value);
    }
    batch.advance_clock(Tick::new(now));
    graph.commit(stamp(seq), batch).unwrap();
    graph.settle_eager(&serial()).unwrap().commands().to_vec()
}

#[test]
fn duplicate_axes_leave_no_mark_producer_obligation_or_wake() {
    let mut graph = CellGraph::new();
    let source = Table::new(&mut graph).source;
    let flag = graph.add_input(1).unwrap();
    let request = || {
        Signal::request(AsyncPolicy::once(), |_| Ok(2)).produces(source, 1, |value, stamp| {
            Some(Cell {
                value: *value,
                stamp,
            })
        })
    };
    let policy = Temporal::After(span(4));
    for spec in [
        request().when(flag, |_| true).when(flag, |_| true),
        request().pace(policy).pace(policy),
        request().at(flag, |_| Tick::ZERO).pace(policy),
    ] {
        assert_eq!(graph.add(spec), Err(Error::DuplicateGate));
        assert_eq!(graph.len(), 1);
        assert!(graph.export_obligations().is_empty());
        assert!(graph.marked().is_empty());
        assert_eq!(graph.next_wake(), None);
    }
    graph.add(request()).expect("key still free");
}

#[test]
fn dynamic_absolute_boundary_replaces_the_indexed_wake() {
    let mut graph = Graph::new();
    let at = graph.add_input(8).unwrap();
    let signal = graph
        .add(Signal::derive(|_| Ok(42)).at(at, |x| Tick::new(*x as u64)))
        .unwrap();
    step(&mut graph, 1, 0, &[]);
    assert_eq!(graph.next_wake(), Some(Tick::new(8)));
    step(&mut graph, 2, 5, &[(at, 12)]);
    assert_eq!(graph.next_wake(), Some(Tick::new(12)));
    step(&mut graph, 3, 8, &[]);
    assert_eq!(graph.peek(signal), Ok(None));
    step(&mut graph, 4, 9, &[(at, 7)]);
    assert_eq!(graph.peek(signal), Ok(Some(&42)));
    assert_eq!(graph.next_wake(), None);
}

#[test]
fn equal_switch_relinks_all_modes_and_history_advances_only_on_publication() {
    let mut graph = Graph::new();
    let choose = graph.add_input(1).unwrap();
    let north = graph.add_input(5).unwrap();
    let south = graph.add_input(5).unwrap();
    let open = graph.add_input(1).unwrap();
    let selected = move |r: &mut worth_signal::Reads<'_, u64, i64>| {
        let id = if *r.get(choose)? == 1 { north } else { south };
        Ok(*r.get(id)?)
    };
    let pace = Temporal::Debounce(span(5));
    let pure = graph
        .add(Signal::derive(selected).when(open, |x| *x == 1).pace(pace))
        .unwrap();
    let history = graph
        .add(
            Signal::history(move |r, prev| Ok(selected(r)? + prev.copied().unwrap_or(0)))
                .pace(pace)
                .when(open, |x| *x == 1),
        )
        .unwrap();
    let request = graph
        .add(
            Signal::request(AsyncPolicy::once(), selected)
                .pace(pace)
                .when(open, |x| *x == 1),
        )
        .unwrap();
    graph
        .add(Signal::derive(move |r| Ok(*r.get(request)?)))
        .unwrap();
    assert!(step(&mut graph, 1, 0, &[]).is_empty());
    assert!(step(&mut graph, 2, 5, &[(open, 0)]).is_empty());
    assert_eq!(graph.next_wake(), None);
    step(&mut graph, 3, 6, &[(open, 1)]);
    step(&mut graph, 4, 10, &[(choose, 0)]);
    assert_eq!(graph.next_wake(), Some(Tick::new(15)));
    let mut unrelated = Batch::new();
    unrelated.set(north, 20);
    assert!(graph
        .commit(stamp(5), unrelated)
        .unwrap()
        .entered()
        .is_empty());
    let start = step(&mut graph, 6, 15, &[]);
    assert!(matches!(
        start.as_slice(),
        [Command::Start { request: 5, .. }]
    ));
    assert_eq!(graph.peek(history), Ok(Some(&5)));
    step(&mut graph, 7, 16, &[(south, 7)]);
    step(&mut graph, 8, 17, &[(south, 9)]);
    assert_eq!(graph.peek(pure), Ok(Some(&5)));
    assert_eq!(graph.next_wake(), Some(Tick::new(22)));
    assert!(matches!(
        step(&mut graph, 9, 22, &[]).as_slice(),
        [Command::Start { request: 9, .. }]
    ));
    assert_eq!(graph.peek(history), Ok(Some(&14)));
    assert_eq!(graph.peek(pure), Ok(Some(&9)));
}

#[test]
fn native_deadline_beats_equality_in_both_orders_and_never_rounds_down() {
    for (ns, timer_first) in [(1998, false), (1999, false), (1999, true), (2000, false)] {
        let mut f = Fetch::declare(
            AsyncPolicy {
                timeout: Some(span(1)),
                ..AsyncPolicy::once()
            },
            1,
        );
        let mut initial = Batch::new();
        initial.advance_clock(Tick::from_nanos(999).unwrap());
        f.graph.commit(stamp(1), initial).unwrap();
        let started = f.settle();
        let token = issued(&started, f.fetch, 0);
        assert_eq!(f.graph.next_wake(), Some(Tick::new(2)));
        let at = Tick::from_nanos(ns).unwrap();
        if timer_first {
            let mut clock = Batch::new();
            clock.advance_clock(at);
            f.graph.commit(stamp(2), clock).unwrap();
            assert_eq!(f.settle(), [f.cancel(0)]);
        }
        let mut reply = Batch::new();
        reply
            .advance_clock(at)
            .complete(f.fetch, token, Completion::Succeeded(7));
        let result = f.graph.commit(stamp(3), reply);
        if timer_first {
            assert!(matches!(
                result,
                Err(worth_signal::StoreFault::Domain(Error::StaleAttempt { .. }))
            ));
        } else {
            result.unwrap();
        }
        let commands = f.settle();
        if ns < 1999 {
            assert_eq!(f.shown(0), 7);
        } else {
            assert_eq!(f.phase(), Phase::Failed { tries: 1 });
            assert_eq!(f.shown(0), -2);
            assert!(f.obligation().result.is_none());
            if !timer_first {
                assert_eq!(commands, [f.cancel(0)]);
            }
        }
    }
}

#[test]
fn impossible_successor_rolls_back_the_whole_settlement() {
    assert_eq!(Tick::from_nanos(u128::from(u64::MAX) * 1000 + 1), None);
    assert_eq!(Tick::new(u64::MAX).wake_nanos(0), None);
    assert_eq!(Tick::new(1).wake_nanos(u64::MAX), None);
    for temporal in [
        None,
        Some(Temporal::Interval {
            period: span(1),
            missed: MissedTicks::CollapseToOne,
        }),
    ] {
        let mut graph: Graph<u64, i64> = Graph::new();
        for timeout in [None, Some(span(1))] {
            let spec = Signal::request(
                AsyncPolicy {
                    timeout,
                    ..AsyncPolicy::once()
                },
                |_| Ok(1),
            );
            let node = graph
                .add(match temporal {
                    None => spec,
                    Some(policy) => spec.pace(policy),
                })
                .unwrap();
            graph
                .add(Signal::derive(move |r| Ok(*r.get(node)?)))
                .unwrap();
        }
        let mut clock = Batch::new();
        clock.advance_clock(Tick::new(u64::MAX));
        graph.commit(stamp(1), clock).unwrap();
        let before = graph.export_obligations();
        assert!(matches!(
            graph.settle_eager(&serial()),
            Err(worth_signal::StoreFault::Domain(Error::TimeOverflow))
        ));
        assert_eq!(graph.export_obligations(), before);
        assert_eq!(graph.next_wake(), None);
    }
}

#[test]
fn identical_numeric_ids_from_an_independent_graph_cannot_complete_work() {
    let mut f = Fetch::new(AsyncPolicy::once(), 1);
    let other = Fetch::new(AsyncPolicy::once(), 1);
    let mut reply = Batch::new();
    reply.complete(
        f.fetch,
        issued(&other.first, other.fetch, 0),
        Completion::Succeeded(19),
    );
    assert!(matches!(f.commit(reply), Err(Error::StaleAttempt { .. })));
    assert_eq!(f.graph.serving(f.fetch), Ok(Serving::Loading));
}

#[test]
fn busy_polls_collapse_and_never_cut_short_backoff() {
    let mut graph = Graph::new();
    let policy = AsyncPolicy {
        retry: RetryPolicy {
            limit: RetryLimit::WhileDemanded,
            backoff: Backoff::Fixed(span(9)),
        },
        ..AsyncPolicy::once()
    };
    let poll = graph
        .add(Signal::request(policy, |_| Ok(3)).pace(Temporal::Interval {
            period: span(2),
            missed: MissedTicks::CollapseToOne,
        }))
        .unwrap();
    graph
        .add(Signal::derive(move |r| Ok(*r.get(poll)?)))
        .unwrap();
    step(&mut graph, 1, 0, &[]);
    let first = step(&mut graph, 2, 2, &[]);
    assert!(step(&mut graph, 3, 5, &[]).is_empty());
    assert_eq!(graph.next_wake(), None);
    let mut fail = Batch::new();
    fail.advance_clock(Tick::new(6))
        .complete(poll, issued(&first, poll, 0), Completion::Failed);
    graph.commit(stamp(4), fail).unwrap();
    assert!(graph.settle_eager(&serial()).unwrap().commands().is_empty());
    assert_eq!(graph.next_wake(), Some(Tick::new(15)));
    for (seq, at) in [(5, 10), (6, 12), (7, 14)] {
        assert!(step(&mut graph, seq, at, &[]).is_empty());
        assert_eq!(graph.next_wake(), Some(Tick::new(15)));
    }
    let retry = step(&mut graph, 8, 15, &[]);
    assert_eq!(retry.len(), 1);
    assert_eq!(graph.next_wake(), Some(Tick::new(16)));
    let mut done = Batch::new();
    done.complete(poll, issued(&retry, poll, 1), Completion::Succeeded(8));
    graph.commit(stamp(9), done).unwrap();
    assert!(graph.settle_eager(&serial()).unwrap().commands().is_empty());
    assert_eq!(graph.serving(poll), Ok(Serving::Ready(&8)));
    assert_eq!(step(&mut graph, 10, 16, &[]).len(), 1);
}

#[test]
fn selected_edits_and_handoffs_follow_the_quiet_window() {
    let count = std::env::var("WORTH_DST_SEEDS")
        .map_or(128, |s| s.parse::<u64>().expect("positive seed count"));
    assert!(count > 0);
    for seed in 1..=count {
        let mut rng = Seed(seed);
        let mut graph = Graph::new();
        let choice = graph.add_input(0).unwrap();
        let inputs = [graph.add_input(1).unwrap(), graph.add_input(1).unwrap()];
        let reader = graph.add_input(0).unwrap();
        let node = graph
            .add(
                Signal::request(AsyncPolicy::once(), move |r| {
                    let at = *r.get(choice)? as usize;
                    Ok(*r.get(inputs[at])?)
                })
                .pace(Temporal::Debounce(span(3))),
            )
            .unwrap();
        for id in 0..2 {
            graph
                .add(Signal::derive(move |r| {
                    if *r.get(reader)? == id {
                        Ok(*r.get(node)?)
                    } else {
                        Ok(0)
                    }
                }))
                .unwrap();
        }
        step(&mut graph, 1, 0, &[]);
        let (mut due, mut selected, mut active) = (Some(3), 0, 0);
        let mut values = [1, 1];
        for now in 1..=32 {
            let mut edits = Vec::new();
            match rng.below(6) {
                0 => {
                    selected = 1 - selected;
                    edits.push((choice, selected as i64));
                    due = Some(now + 3);
                }
                1 | 2 => {
                    let i = rng.below(2) as usize;
                    values[i] += 1;
                    edits.push((inputs[i], values[i]));
                    if i == selected {
                        due = Some(now + 3);
                    }
                }
                3 => {
                    active = 1 - active;
                    edits.push((reader, active));
                }
                _ => {}
            }
            let commands = step(&mut graph, now + 1, now, &edits);
            let starts: Vec<_> = commands
                .iter()
                .filter_map(|c| match c {
                    Command::Start { request, .. } => Some(*request),
                    Command::Cancel { .. } => None,
                })
                .collect();
            let expected = if due == Some(now) {
                due = None;
                vec![values[selected]]
            } else {
                vec![]
            };
            assert_eq!(starts, expected, "seed {seed}, tick {now}");
            assert_eq!(
                graph.next_wake(),
                due.map(Tick::new),
                "seed {seed}, tick {now}"
            );
        }
    }
}
