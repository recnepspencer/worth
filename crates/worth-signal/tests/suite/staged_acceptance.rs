//! Speculation must not expose observations before the graph accepts
//! them. A successful acceptance uses the same journal and cutoff as pull.
use crate::{over_cells, serial, set_inputs, shown, stamp, Cell, CellGraph, Fetch, Table};
use worth_signal::{AsyncPolicy, Batch, Completion, Error, Serving, Signal, Tick, TickSpan};

#[test]
fn a_fork_cannot_install_another_branchs_wave_at_the_same_stamp() {
    let mut graph = CellGraph::new();
    let node = graph.add(over_cells(|_| Ok(1))).unwrap();
    let wave = graph
        .evaluate_wave(&[node], &serial(), |_, _| Ok((1, ())))
        .unwrap();
    let mut fork = graph.clone();
    assert!(!fork.wave_holds(&wave));
    assert!(matches!(
        fork.accept_wave(wave),
        Err(worth_signal::StoreFault::Domain(Error::StaleStamp { .. }))
    ));
    assert_eq!(fork.marked(), [node]);
    assert_eq!(fork.peek(node).unwrap(), None);
}

#[test]
fn rejected_cold_producer_misses_never_expand_the_accepted_graph() {
    let mut graph = CellGraph::new();
    let rows = Table::new(&mut graph);
    let source = rows.source;
    let node = graph.add(over_cells(|_| Ok(0))).unwrap();
    graph.track_unbound_producers();
    let attempt = |key| {
        graph
            .evaluate_wave(&[node], &serial(), |_, reads| {
                let value = reads.producer_value(source, &key)?.copied().unwrap_or(0);
                Ok((value, key))
            })
            .unwrap()
    };
    let dropped = attempt(7);
    let accepted = attempt(8);
    drop(dropped);
    assert_eq!(graph.peek(node).unwrap(), None);
    let (report, records) = graph.accept_wave(accepted).unwrap();
    assert_eq!(report.evaluated(), 1);
    assert_eq!(records, [(node, 8)]);
    assert_eq!(graph.take_unbound_producers(), [(8, node)].into());
}

#[test]
fn a_missing_point_or_empty_range_cannot_survive_a_new_binding() {
    for point in [true, false] {
        let mut graph = CellGraph::new();
        let rows = Table::new(&mut graph);
        let source = rows.source;
        let reader = graph.add(over_cells(|_| Ok(0))).unwrap();
        let mut fork = graph.clone();
        fork.settle_wave(&[reader], &serial(), |_, reads| {
            if point {
                assert!(reads.row(source, &5)?.is_none());
            } else {
                assert_eq!(reads.scan(source, &4..=&6, |_, _| {})?, 0);
            }
            Ok((0, ()))
        })
        .unwrap();
        let saved: Vec<_> = fork.recorded_reads(reader).unwrap().collect();
        let made =
            over_cells(|_| Ok(1)).produces(source, 5, |v, stamp| Some(Cell { value: *v, stamp }));
        graph.add(made).unwrap();
        let clear = graph.clear_reads(&saved, []).unwrap();
        let (_, records) = graph
            .settle_wave(&[reader], &serial(), |_, r| {
                Ok((1, r.replay_exact(fork.clock(), &clear)))
            })
            .unwrap();
        assert_eq!(records, [(reader, false)]);
    }
}

#[test]
fn dirty_inputs_and_repeated_changes_at_one_revision_reject_stale_values() {
    let mut graph = CellGraph::new();
    let input = graph.add(over_cells(|_| Ok(1))).unwrap();
    graph
        .settle_wave(&[input], &serial(), |_, _| Ok((1, ())))
        .unwrap();
    let reader = graph.add(over_cells(move |r| Ok(*r.get(input)?))).unwrap();
    let wave = graph
        .evaluate_wave(&[reader], &serial(), |_, r| Ok((*r.get(input)?, ())))
        .unwrap();
    let mut fork = graph.clone();
    assert_eq!(fork.get(reader, &serial()).unwrap(), Some(&1));
    let saved: Vec<_> = fork.recorded_reads(reader).unwrap().collect();
    graph.reschedule(&[input]).unwrap();
    let clear = graph.clear_reads(&saved, []).unwrap();
    let blocked = graph
        .evaluate_wave(&[reader], &serial(), |_, r| {
            assert!(!r.replay_exact(fork.clock(), &clear));
            Ok((*r.get(input)?, ()))
        })
        .unwrap();
    assert!(!graph.wave_holds(&blocked));
    graph
        .settle_wave(&[input], &serial(), |_, _| Ok((2, ())))
        .unwrap();
    assert!(graph.accept_wave(wave).is_err());
    assert_eq!(graph.get(reader, &serial()).unwrap(), Some(&2));
}

#[test]
fn blocked_siblings_only_make_partial_progress_on_the_original_snapshot() {
    let mut graph = CellGraph::new();
    let input = graph.add(over_cells(|_| Ok(9))).unwrap();
    let ready = graph.add(over_cells(|_| Ok(3))).unwrap();
    let waiting = graph.add(over_cells(move |r| Ok(*r.get(input)?))).unwrap();
    let wave = graph
        .evaluate_wave(&[ready, waiting], &serial(), |id, reads| {
            Ok((if id == ready { 3 } else { *reads.get(input)? }, id))
        })
        .unwrap();
    assert!(!graph.wave_holds(&wave));
    let (report, accepted) = graph.accept_wave(wave).unwrap();
    assert_eq!(report.waits(), &[(waiting, input)]);
    assert_eq!(accepted, [(ready, ready)]);
    assert_eq!(graph.marked(), [input, waiting]);
    let blocked = graph
        .evaluate_wave(&[waiting], &serial(), |_, r| Ok((*r.get(input)?, ())))
        .unwrap();
    graph.get(input, &serial()).unwrap();
    assert!(graph.accept_wave(blocked).is_err());
    assert_eq!(graph.get(waiting, &serial()).unwrap(), Some(&9));
}

#[test]
fn replacement_reads_survive_equal_outputs_and_refuse_a_later_write() {
    let mut graph = CellGraph::new();
    let mut rows = Table::new(&mut graph);
    let source = rows.source;
    rows.put(1, 7).put(2, 7).commit(&mut graph, 1).unwrap();
    let node = graph.add(over_cells(|_| Ok(7))).unwrap();
    let proposal = |g: &CellGraph, key| {
        g.evaluate_wave(&[node], &serial(), |_, r| {
            Ok((r.row(source, &key)?.unwrap().value, key))
        })
        .unwrap()
    };
    graph.accept_wave(proposal(&graph, 1)).unwrap();
    graph.reschedule(&[node]).unwrap();
    let next = proposal(&graph, 2);
    let mut fork = graph.clone();
    fork.accept_wave(proposal(&fork, 2)).unwrap();
    let saved: Vec<_> = fork.recorded_reads(node).unwrap().collect();
    rows.put(3, 4).commit(&mut graph, 2).unwrap();
    // Whole waves stay local even across unrelated writes. Exact reads
    // transfer to the canonical verifier and replace the old dependencies.
    assert!(graph.accept_wave(next).is_err());
    let clear = graph.clear_reads(&saved, []).unwrap();
    let (report, records) = graph
        .settle_wave(&[node], &serial(), |_, r| {
            assert!(r.replay_exact(fork.clock(), &clear));
            Ok((7, 2))
        })
        .unwrap();
    assert_eq!(report.cut_off(), 1);
    assert_eq!(records, [(node, 2)]);
    rows.put(1, 8).commit(&mut graph, 3).unwrap();
    assert!(graph.is_current(node).unwrap());
    rows.put(2, 9).commit(&mut graph, 4).unwrap();
    let clear = graph.clear_reads(&saved, []).unwrap();
    graph
        .settle_wave(&[node], &serial(), |_, r| {
            assert!(!r.replay_exact(fork.clock(), &clear));
            Ok((r.row(source, &2)?.unwrap().value, ()))
        })
        .unwrap();
    assert_eq!(graph.peek(node).unwrap(), Some(&9));
}

#[test]
fn direct_revision_observations_expire_even_on_an_empty_commit() {
    let mut graph = CellGraph::new();
    let reader = graph.add(over_cells(|_| Ok(0))).unwrap();
    let proposal = graph
        .evaluate_wave(&[reader], &serial(), |_, r| Ok((0, r.revision())))
        .unwrap();
    graph.commit(stamp(1), Batch::new()).unwrap();
    assert!(!graph.wave_holds(&proposal));
}

#[test]
fn a_clock_advance_expires_a_stale_response_without_active_readers() {
    let mut f = Fetch::new(
        AsyncPolicy {
            stale_while_revalidate: TickSpan::new(3),
            ..AsyncPolicy::once()
        },
        1,
    );
    f.complete(0, Completion::Succeeded(42)).unwrap();
    f.set(f.query, 2);
    f.set(f.flags[0], 0);
    let request = f.fetch;
    let graph = &mut f.graph;
    assert_eq!(graph.next_wake(), None);
    assert_eq!(
        graph.serving(request),
        Ok(Serving::StaleWhileRevalidating(&42))
    );
    let reader = graph
        .add(Signal::derive(move |r| Ok(shown(r.serving(request)?))))
        .unwrap();
    let mut fork = graph.clone();
    assert_eq!(fork.get(reader, &serial()).unwrap(), Some(&1042));
    let saved: Vec<_> = fork.recorded_reads(reader).unwrap().collect();
    let mut tick = Batch::new();
    tick.advance_clock(Tick::new(3));
    graph.commit(stamp(4), tick).unwrap();
    assert_eq!(graph.serving(request), Ok(Serving::Loading));
    assert!(graph.is_current(request).unwrap());
    let clear = graph.clear_reads(&saved, []).unwrap();
    let none = graph.clear_reads(&[], []).unwrap();
    graph
        .settle_wave(&[reader], &serial(), |_, r| {
            assert!(!r.replay_exact(fork.clock(), &clear));
            // Even a computation without recorded edges must honor its clock.
            assert!(!r.replay_exact(fork.clock(), &none));
            Ok((shown(r.serving(request)?), ()))
        })
        .unwrap();
    assert_eq!(graph.peek(reader).unwrap(), Some(&-1));
}

#[test]
fn a_held_upstream_cannot_replay_as_a_fresh_read() {
    let mut graph = CellGraph::new();
    let gate = graph.add_input(1).unwrap();
    let input = graph
        .add(over_cells(|_| Ok(5)).when(gate, |v| *v == 1))
        .unwrap();
    let reader = graph.add(over_cells(move |r| Ok(*r.get(input)?))).unwrap();
    assert_eq!(graph.get(reader, &serial()).unwrap(), Some(&5));
    set_inputs(&mut graph, 1, &[(gate, 0)]);
    assert_eq!(graph.get(reader, &serial()).unwrap(), Some(&5));
    assert!(graph.explain(input).unwrap().held);
    // Record after closure so the version still matches. Replay would
    // otherwise appear safe while silently losing the inherited hold.
    let saved: Vec<_> = graph.recorded_reads(reader).unwrap().collect();
    let clock = graph.clock();
    graph.reschedule(&[reader]).unwrap();
    let clear = graph.clear_reads(&saved, []).unwrap();
    let (_, records) = graph
        .settle_wave(&[reader], &serial(), |_, r| {
            assert!(!r.replay_exact(clock, &clear));
            Ok((*r.get(input)?, ()))
        })
        .unwrap();
    assert_eq!(records.len(), 1);
    assert!(graph.explain(reader).unwrap().held);
}

#[test]
fn rescheduling_a_skipped_clean_node_rejects_the_entire_wave() {
    let mut graph = CellGraph::new();
    let clean = graph.add(over_cells(|_| Ok(1))).unwrap();
    graph.get(clean, &serial()).unwrap();
    let dirty = graph.add(over_cells(|_| Ok(2))).unwrap();
    let wave = graph
        .evaluate_wave(&[clean, dirty], &serial(), |id, _| {
            Ok((if id == clean { 1 } else { 2 }, id))
        })
        .unwrap();
    assert!(graph.wave_holds(&wave));
    graph.reschedule(&[clean]).unwrap();
    assert!(!graph.wave_holds(&wave));
    assert!(matches!(
        graph.accept_wave(wave),
        Err(worth_signal::StoreFault::Domain(Error::StaleStamp { .. }))
    ));
    assert_eq!(graph.marked(), [clean, dirty]);
    assert_eq!(graph.peek(dirty).unwrap(), None);
}

#[test]
fn failed_replay_leaves_no_partial_edges_on_the_fallback() {
    let mut graph = CellGraph::new();
    let a = graph.add_input(1).unwrap();
    let b = graph.add_input(2).unwrap();
    let reader = graph
        .add(over_cells(move |r| Ok(*r.get(a)? + *r.get(b)?)))
        .unwrap();
    graph.get(reader, &serial()).unwrap();
    let clock = graph.clock();
    let reads: Vec<_> = graph.recorded_reads(reader).unwrap().collect();
    set_inputs(&mut graph, 1, &[(b, 4)]);
    let clear = graph.clear_reads(&reads, []).unwrap();
    graph
        .settle_wave(&[reader], &serial(), |_, r| {
            assert!(!r.replay_exact(clock, &clear));
            Ok((*r.get(b)?, ()))
        })
        .unwrap();
    let actual: Vec<_> = graph.recorded_reads(reader).unwrap().collect();
    assert!(
        matches!(actual.as_slice(), [worth_signal::SettledRead::Node {node, ..}] if *node == b)
    );
}

#[test]
fn a_rechecked_reader_runs_only_if_what_it_read_has_changed() {
    let mut graph = CellGraph::new();
    let input = graph.add_input(5).unwrap();
    let reader = graph.add(over_cells(move |r| Ok(*r.get(input)?))).unwrap();
    graph.get(reader, &serial()).unwrap();
    let settle = |graph: &mut CellGraph| {
        let (_, ran) = graph
            .settle_wave(&[reader], &serial(), |_, r| {
                let value = *r.get(input)?;
                Ok((value, value))
            })
            .unwrap();
        ran
    };
    assert_eq!(graph.recheck(&[reader]).unwrap(), [reader]);
    assert_eq!(graph.marked(), [reader]);
    assert_eq!(settle(&mut graph), [], "its reads stand");
    assert!(graph.is_current(reader).unwrap());

    graph.recheck(&[reader]).unwrap();
    set_inputs(&mut graph, 1, &[(input, 6)]);
    assert_eq!(settle(&mut graph), [(reader, 6)]);

    // Asked to run, it runs whatever its reads say, and a later recheck
    // does not take that back.
    graph.reschedule(&[reader]).unwrap();
    graph.recheck(&[reader]).unwrap();
    assert_eq!(settle(&mut graph), [(reader, 6)]);
}
