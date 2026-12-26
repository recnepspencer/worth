//! The driver may return an issued token. Computations stay synchronous.

use crate::{issued, serial, shown, stamp};
use worth_signal::{AsyncPolicy, Batch, Completion, Graph, Signal};

#[test]
fn only_owned_requests_and_issued_completions_cross_the_driver_boundary() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/rejected/*.rs");
    cases.pass("tests/suite/ui/lawful/*.rs");
}

#[test]
fn owned_requests_and_issued_completions_mount_cleanly() -> Result<(), worth_signal::Error> {
    fn driver(command: worth_signal::Command<u64>) {
        if let worth_signal::Command::Start {
            node,
            token,
            request,
            ..
        } = command
        {
            Batch::<u64, u64>::new().complete(node, token, Completion::Succeeded(request));
        }
    }

    let mut graph = Graph::<u64, u64>::new();
    let price = graph.add_input(1)?;
    graph.add(Signal::request(AsyncPolicy::once(), move |r| {
        Ok(*r.get(price)?)
    }))?;
    let _ = driver;
    Ok(())
}

#[test]
fn lazy_attempt_can_only_complete_after_command_handoff() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let fetch = graph
        .add(Signal::request(AsyncPolicy::once(), |_| Ok(1)))
        .expect("fetch");
    let lazy = Signal::derive(move |reads| Ok(shown(reads.serving(fetch)?))).lazy();
    let lazy = graph.add(lazy).expect("lazy");
    assert_eq!(graph.get(lazy, &serial()), Ok(Some(&-1)));
    let report = graph.settle_eager(&serial()).expect("handoff");
    let mut batch = Batch::new();
    batch.complete(
        fetch,
        issued(report.commands(), fetch, 0),
        Completion::Succeeded(9),
    );
    graph.commit(stamp(1), batch).unwrap();
    let report = graph.settle_eager(&serial()).expect("settle");
    assert_eq!(report.commands(), []);
    assert_eq!(graph.get(lazy, &serial()), Ok(Some(&9)));
}

#[test]
fn removal_and_replacement_in_one_revision_preserve_the_issued_attempt() {
    let mut f = crate::Fetch::new(
        AsyncPolicy {
            timeout: worth_signal::TickSpan::new(5),
            ..AsyncPolicy::once()
        },
        2,
    );
    f.set(f.flags[1], 0);
    let mut handoff = Batch::new();
    handoff.remove(f.readers[0]).set(f.flags[1], 1);
    assert_eq!(f.commit(handoff), Ok(vec![]));
    assert_eq!(f.obligation().waiters, vec![f.readers[1]]);
    assert_eq!(f.graph.next_wake(), Some(worth_signal::Tick::new(5)));
    f.complete(0, Completion::Succeeded(17)).unwrap();
    assert_eq!(f.shown(1), 17);
}

#[test]
fn held_formulas_cannot_authorize_work_or_keep_a_produced_row_visible() {
    use crate::{Cell, CellGraph, Table};
    use worth_signal::{Command, Serving};
    let mut graph = CellGraph::new();
    let source = Table::new(&mut graph).source;
    let allowed = graph.add_input(1).unwrap();
    let producer = graph
        .add(
            Signal::derive(|_| Ok(5))
                .when(allowed, |a| *a == 1)
                .produces(source, 1, |v, stamp| Some(Cell { value: *v, stamp })),
        )
        .unwrap();
    let row = graph
        .add(crate::over_cells(move |r| {
            Ok(r.row(source, &1)?.map_or(-1, |v| v.value))
        }))
        .unwrap();
    let fetch = graph
        .add(Signal::request(AsyncPolicy::once(), move |r| {
            Ok(*r.get(producer)?)
        }))
        .unwrap();
    graph
        .add(Signal::derive(move |r| Ok(*r.get(fetch)?)))
        .unwrap();
    let first = graph.settle_eager(&serial()).unwrap();
    assert!(matches!(
        first.commands(),
        [Command::Start { request: 5, .. }]
    ));
    assert_eq!(graph.peek(row), Ok(Some(&5)));
    crate::set_inputs(&mut graph, 1, &[(allowed, 0)]);
    let closed = graph.settle_eager(&serial()).unwrap();
    assert!(matches!(closed.commands(), [Command::Cancel { .. }]));
    assert_eq!(graph.peek(producer), Ok(Some(&5)));
    assert_eq!(graph.serving(producer), Ok(Serving::Loading));
    assert_eq!(graph.peek(row), Ok(Some(&-1)));
    crate::set_inputs(&mut graph, 2, &[(allowed, 1)]);
    let reopened = graph.settle_eager(&serial()).unwrap();
    assert!(matches!(
        reopened.commands(),
        [Command::Start { request: 5, .. }]
    ));
    assert_eq!(graph.peek(row), Ok(Some(&5)));
}

#[test]
fn partial_pull_does_not_cancel_before_an_eager_reader_takes_over() {
    let mut f = crate::Fetch::new(AsyncPolicy::once(), 2);
    f.set(f.flags[1], 0);
    crate::set_inputs(&mut f.graph, 2, &[(f.flags[0], 0), (f.flags[1], 1)]);
    assert_eq!(f.graph.get(f.readers[0], &serial()), Ok(Some(&0)));
    assert_eq!(f.settle(), []);
    assert_eq!(f.obligation().waiters, [f.readers[1]]);
    let mut reply = Batch::new();
    reply.complete(
        f.fetch,
        issued(&f.first, f.fetch, 0),
        Completion::Succeeded(21),
    );
    f.graph.commit(stamp(3), reply).unwrap();
    assert_eq!(f.settle(), []);
    assert_eq!(f.shown(1), 21);
}

#[test]
fn timeout_consumes_a_busy_refresh_and_the_next_period_can_restart() {
    use worth_signal::{Command, MissedTicks, Temporal, Tick, TickSpan};
    for callback in [false, true] {
        let mut token = None;
        let mut graph: Graph<u64, i64> = Graph::new();
        let request = graph
            .add(
                Signal::request(
                    AsyncPolicy {
                        timeout: TickSpan::new(3),
                        ..AsyncPolicy::once()
                    },
                    |_| Ok(1),
                )
                .pace(Temporal::Interval {
                    period: TickSpan::ONE,
                    missed: MissedTicks::CollapseToOne,
                }),
            )
            .unwrap();
        graph
            .add(Signal::derive(move |r| Ok(*r.get(request)?)))
            .unwrap();
        graph.settle_eager(&serial()).unwrap();
        for now in 1..=5 {
            let mut batch = Batch::new();
            batch.advance_clock(Tick::new(now));
            if callback && now == 4 {
                batch.complete(request, token.take().unwrap(), Completion::Succeeded(42));
            }
            graph.commit(stamp(now), batch).unwrap();
            let report = graph.settle_eager(&serial()).unwrap();
            match now {
                1 => token = Some(issued(report.commands(), request, 0)),
                5 => assert!(matches!(report.commands(), [Command::Start { .. }])),
                4 => {
                    assert!(matches!(report.commands(), [Command::Cancel { .. }]));
                    assert_eq!(graph.next_wake(), Some(Tick::new(5)));
                }
                _ => assert!(report.commands().is_empty()),
            }
        }
    }
}

#[test]
fn a_partial_period_does_not_skip_the_next_interval() {
    use worth_signal::{MissedTicks, Temporal, Tick, TickSpan};
    let policy = Temporal::Interval {
        period: TickSpan::ONE,
        missed: MissedTicks::CollapseToOne,
    };
    let start = policy.decide(Default::default(), true, Tick::from_nanos(999).unwrap());
    let fired = policy.decide(start.state(), false, Tick::new(2));
    assert_eq!(fired.skipped(), 0);
    assert_eq!(fired.wake(), Tick::from_nanos(2999));
}
