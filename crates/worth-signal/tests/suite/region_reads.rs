//! Regions read as ordinary dependencies: who a moved row reaches, what a
//! read that found nothing keeps, and what lets a computation made on one
//! graph be taken by another.

mod explanations;
pub(crate) mod plane;

use plane::{moved, span, Plane};
use worth_signal::{
    Batch, CausalBudget, Cause, Error, ImpactSeed, NodeId, OutsidePhase, Reading, SettledRead,
    Signal,
};

use crate::{serial, stamp};

const FUEL: CausalBudget = CausalBudget {
    max_depth: 8,
    max_nodes: 64,
};

#[test]
fn impact_of_a_moved_row_names_the_readers_it_left_and_entered() {
    let mut plane = Plane::new();
    let left = plane.watch(span(1, 0, 10));
    let entered = plane.watch(span(1, 20, 30));
    let _passed_over = plane.watch(span(1, 11, 19));
    let _other_floor = plane.watch(span(2, 0, 30));
    let below = Signal::derive(move |reads| Ok(*reads.get(entered)?));
    let below = plane.graph.add(below).unwrap();
    plane.settle();
    plane.graph.settle_eager(&serial()).unwrap();

    let impact = |before, after| {
        let seed = ImpactSeed::Region(plane.source, moved(before, after));
        plane.graph.impact(&[seed], FUEL).unwrap().readers
    };
    let across = impact(Some((1, 5)), Some((1, 25)));
    assert_eq!(across, [(1, left), (1, entered), (2, below)]);
    assert_eq!(impact(Some((1, 5)), Some((1, 6))), []);
    assert_eq!(impact(None, Some((1, 30))), [(1, entered), (2, below)]);
    assert_eq!(impact(Some((1, 0)), None), [(1, left)]);
}

#[test]
fn a_region_that_held_nothing_runs_once_when_a_row_enters_it() {
    let mut plane = Plane::new();
    let reader = plane.watch(span(1, 0, 10));
    plane.settle();
    let (entered, _) = plane.write(&[(7, Some((1, 10)))]);
    let crossed: Vec<_> = entered.crossed().collect();
    assert_eq!(crossed, [(reader, &span(1, 0, 10))]);
    assert_eq!(plane.settle().1, [reader]);
    plane.assert_scratch();
    for outside in [(1, 11), (2, 5)] {
        let (beside, _) = plane.write(&[(8, Some(outside))]);
        assert_eq!(beside.entered(), []);
        assert_eq!(plane.settle().1, []);
    }
    plane.assert_scratch();
}

#[test]
fn a_crossed_reader_with_an_equal_answer_stops_there() {
    let mut plane = Plane::new();
    let reader = plane.watch(span(1, 0, 10));
    let below = Signal::derive(move |reads| Ok(*reads.get(reader)?));
    let below = plane.graph.add(below).unwrap();
    plane.write(&[(1, Some((1, 1))), (2, Some((1, 2))), (3, Some((1, 50)))]);
    plane.settle();
    plane.graph.settle_eager(&serial()).unwrap();
    plane.write(&[(1, None), (2, None), (3, Some((1, 3)))]);
    let (report, ran) = plane.settle();
    assert_eq!((ran, report.cut_off()), (vec![reader], 1));
    let rest = plane.graph.settle_eager(&serial()).unwrap();
    assert_eq!(rest.evaluated(), 0);
    assert_eq!(plane.graph.peek(below), Ok(Some(&3)));
}

#[test]
fn a_reader_follows_the_region_it_last_read() {
    let mut plane = Plane::new();
    let reader = plane.watch(span(1, 0, 10));
    plane.settle();
    plane.readers.insert(reader, span(1, 100, 110));
    plane.write(&[(1, Some((1, 5)))]);
    plane.settle();
    assert_eq!(plane.write(&[(1, Some((1, 90)))]).0.entered(), []);
    assert_eq!(plane.write(&[(1, Some((1, 100)))]).0.entered(), [reader]);
    plane.settle();
    plane.assert_scratch();
}

#[test]
fn an_abandoned_evaluation_leaves_the_same_region_edges() {
    let mut plane = Plane::new();
    let reader = plane.watch(span(1, 0, 10));
    plane.settle();
    let mut untouched = plane.clone();
    // The speculative reads name another region, and are dropped.
    let source = plane.source;
    for world in [&mut plane, &mut untouched] {
        world.write(&[(1, Some((1, 5)))]);
    }
    let elsewhere = plane.graph.evaluate_wave(&[reader], &serial(), |_, reads| {
        reads.region(source, span(1, 50, 60))?;
        Ok((99, ()))
    });
    drop(elsewhere.unwrap());
    assert_eq!(plane.settle().1, untouched.settle().1);
    for at in [55, 9, 200] {
        let place = [(2, Some((1, at)))];
        let woken = plane.write(&place).0;
        assert_eq!(woken.entered(), untouched.write(&place).0.entered());
        assert_eq!(plane.settle().1, untouched.settle().1);
        plane.assert_scratch();
    }
}

#[test]
fn a_refused_settlement_puts_back_the_regions_it_replaced() {
    let mut graph = plane::SpanGraph::new();
    let rows = worth_ptree::PTree::new(worth_ptree::HeapNodeStore::new());
    let source = graph.add_source(rows).unwrap();
    let floor = graph.add_input(1).unwrap();
    let reader = Signal::derive(move |reads| {
        let floor: i64 = *reads.get(floor)?;
        reads.region(source, span(floor.unsigned_abs(), 0, 10))?;
        Ok(floor)
    });
    let reader = graph.add(reader).unwrap();
    let mut wider = graph.clone();
    wider.add_input(0).unwrap();
    let stranger = wider.add_input(0).unwrap();
    let faulty = Signal::derive(move |reads| match *reads.get(reader)? {
        2 => Ok(*reads.get(stranger)?),
        fine => Ok(fine),
    });
    graph.add(faulty).unwrap();
    graph.settle_eager(&serial()).unwrap();
    let mut batch = Batch::new();
    batch.set(floor, 2);
    graph.commit(stamp(1), batch).unwrap();
    let refused = graph.settle_eager(&serial()).unwrap_err();
    assert_eq!(
        refused,
        worth_signal::StoreFault::Domain(Error::UnknownNode { node: stranger })
    );
    let reached = |floor| {
        let seed = ImpactSeed::Region(source, moved(None, Some((floor, 5))));
        graph.impact(&[seed], FUEL).unwrap().readers.len()
    };
    assert_eq!((reached(1), reached(2)), (2, 0));
}

#[test]
fn a_proof_stands_only_for_the_fork_and_the_state_it_was_made_for() {
    let mut proposer = Plane::new();
    let reader = proposer.watch(span(1, 0, 10));
    let mut quiet = proposer.clone();
    let mut written = proposer.clone();
    proposer.settle();
    let reads = proposer.reads(reader);
    let (_, aside) = quiet.write(&[(4, Some((1, 80)))]);
    written.write(&[(4, Some((1, 4)))]);
    assert_eq!(quiet.revision(), written.revision());

    // Honest evidence for the quiet fork says nothing about its twin.
    let clear = quiet
        .graph
        .clear_reads(&reads, [Some(aside.phase())])
        .unwrap();
    assert!(!written.adopt(reader, 0, &clear));
    assert_eq!(written.graph.peek(reader), Ok(Some(&4)));
    let mut later = quiet.clone();
    assert!(!later.adopt(reader, 0, &clear), "a fork has its own tokens");
    assert!(quiet.adopt(reader, 0, &clear));
    quiet.assert_scratch();

    // Adopting it was itself a settlement, which retired the proof.
    quiet.graph.reschedule(&[reader]).unwrap();
    assert!(!quiet.adopt(reader, 0, &clear));
    let clear = quiet.graph.clear_reads(&reads, []).unwrap();
    let idle = quiet.graph.add(Signal::derive(|_| Ok(0))).unwrap();
    quiet.graph.reschedule(&[reader]).unwrap();
    quiet.graph.get(idle, &serial()).unwrap();
    assert!(!quiet.adopt(reader, 0, &clear), "a savepoint retires it");
}

#[test]
fn no_proof_survives_a_phase_that_crossed_a_region_or_went_missing() {
    let mut proposer = Plane::new();
    let reader = proposer.watch(span(1, 0, 10));
    let mut home = proposer.clone();
    proposer.settle();
    let reads = proposer.reads(reader);
    let (_, entering) = home.write(&[(4, Some((1, 4)))]);
    let (_, leaving) = home.write(&[(4, None)]);
    let (_, beside) = home.write(&[(5, Some((1, 11)))]);
    let proved = |phases: Vec<Option<OutsidePhase<'_, u64, plane::Spans>>>| {
        home.graph.clear_reads(&reads, phases).is_some()
    };
    assert!(proved(vec![]) && proved(vec![Some(beside.phase())]));
    assert!(!proved(vec![Some(entering.phase()), Some(beside.phase())]));
    // The net change over both is none.
    assert!(!proved(vec![Some(entering.phase()), Some(leaving.phase())]));
    assert!(!proved(vec![Some(beside.phase()), None]));
    assert!(!proved(vec![None, Some(beside.phase())]));
}

#[test]
fn no_proof_survives_a_write_inside_a_scanned_range() {
    let mut home = Plane::new();
    let source = home.source;
    let reads = [SettledRead::Range {
        source,
        keys: std::sync::Arc::new(worth_signal::RangeKeys {
            low: 3,
            high: 6,
            part: None,
        }),
        count: 0,
        newest: None,
    }];
    for (key, clear) in [(2, true), (3, false), (6, false), (7, true)] {
        let (_, phase) = home.write(&[(key, Some((1, 0)))]);
        let proof = home.graph.clear_reads(&reads, [Some(phase.phase())]);
        assert_eq!(proof.is_some(), clear, "{key}");
    }
}

#[test]
fn a_reopened_graph_is_crossed_by_what_crossed_its_exporter() {
    let mut plane = Plane::new();
    let spans = [span(1, 0, 10), span(1, 5, 20), span(2, 0, 10)];
    let nodes = spans.map(|span| plane.watch(span));
    plane.write(&[(1, Some((1, 3)))]);
    plane.settle();
    let parts = plane.graph.export_settled();
    let mut reopened = Plane::new();
    for span in plane.readers.values() {
        reopened.watch(span.clone());
    }
    reopened.write(&[(1, Some((1, 3)))]);
    let mut torn = parts.clone();
    let stranger = {
        let mut other = Plane::new().graph;
        let rows = || worth_ptree::PTree::new(worth_ptree::HeapNodeStore::new());
        other.add_source(rows()).unwrap()
    };
    torn.nodes[0].reads = vec![SettledRead::Region {
        source: stranger,
        region: std::sync::Arc::new(span(1, 0, 10)),
    }];
    assert!(matches!(
        reopened.graph.hydrate_settled(torn),
        Err(worth_signal::StoreFault::Domain(Error::UnknownSource { source })) if source == stranger
    ));
    reopened.graph.hydrate_settled(parts).unwrap();
    assert_eq!(reopened.settle().1, [], "nothing runs on opening");
    let moves: [&[(u64, plane::At)]; 3] =
        [&[(1, Some((1, 15)))], &[(9, Some((2, 1)))], &[(1, None)]];
    let expected: [&[NodeId]; 3] = [&nodes[..2], &nodes[2..], &nodes[1..2]];
    for (moves, expected) in moves.into_iter().zip(expected) {
        let crossed = |plane: &mut Plane| plane.write(moves).0.entered().to_vec();
        assert_eq!(crossed(&mut plane), expected);
        assert_eq!(crossed(&mut reopened), expected);
        assert_eq!(plane.settle().1, reopened.settle().1);
        reopened.assert_scratch();
    }
}

#[test]
fn an_explanation_names_the_region_that_was_crossed() {
    let mut plane = Plane::new();
    let reader = plane.watch(span(1, 0, 10));
    plane.settle();
    plane.write(&[(1, Some((1, 3)))]);
    plane.settle();
    let region = std::sync::Arc::new(span(1, 0, 10));
    let source = plane.source;
    assert_eq!(
        plane.graph.explain(reader).unwrap().readings,
        [Reading::Region {
            source,
            region: region.clone()
        }]
    );
    let at = plane.revision();
    let crossed = Cause::Region { source, region, at };
    let chain = [Cause::Node { node: reader, at }, crossed];
    assert_eq!(plane.graph.why_changed(reader).unwrap(), chain);
}

#[test]
fn a_removed_reader_is_crossed_by_nothing() {
    let mut plane = Plane::new();
    let reader = plane.watch(span(1, 0, 10));
    plane.settle();
    let mut batch = Batch::new();
    batch.crossings(plane.source, vec![moved(None, Some((1, 1)))]);
    batch.remove(reader);
    let invalidation = plane.graph.commit(stamp(1), batch).unwrap();
    assert_eq!(invalidation.crossed().count(), 0);
    assert_eq!(invalidation.entered(), []);
    let mut unknown = Batch::new();
    let mut other = Plane::new().graph;
    let rows = worth_ptree::PTree::new(worth_ptree::HeapNodeStore::new());
    let source = other.add_source(rows).unwrap();
    unknown.crossings(source, vec![moved(None, Some((1, 1)))]);
    let refused = plane.graph.commit(stamp(2), unknown);
    assert_eq!(
        refused,
        Err(worth_signal::StoreFault::Domain(Error::UnknownSource {
            source
        }))
    );
}

#[test]
fn readers_moving_together_keep_exact_point_range_and_region_impact() {
    let mut plane = Plane::new();
    let source = plane.source;
    let nodes = [plane.watch(span(1, 0, 0)), plane.watch(span(1, 0, 0))];
    let settle = |plane: &mut Plane, base: u64| {
        plane
            .graph
            .settle_wave(&nodes, &serial(), |node, reads| {
                // Both readers share a point, but have disjoint closed ranges.
                // The point repeats and the range's lower bound stays fixed.
                let low = if node == nodes[0] { 10 } else { 20 };
                reads.row(source, &base)?;
                reads.row(source, &base)?;
                reads.scan(source, &low..=&(low + base), |_, _| {})?;
                reads.region(source, span(base, 0, 1))?;
                Ok((0, ()))
            })
            .unwrap();
    };
    settle(&mut plane, 3);
    let prior = plane.clone();
    plane.graph.reschedule(&nodes).unwrap();
    settle(&mut plane, 1);
    let both = [(1, nodes[0]), (1, nodes[1])];
    for (world, current, absent) in [(&plane, 1, 3), (&prior, 3, 1)] {
        let impact = |seed| world.graph.impact(&[seed], FUEL).unwrap().readers;
        assert_eq!(impact(ImpactSeed::Row(source, current)), both);
        assert!(impact(ImpactSeed::Row(source, absent)).is_empty());
        for (node, low) in nodes.into_iter().zip([10, 20]) {
            assert_eq!(impact(ImpactSeed::Row(source, low + current)), [(1, node)]);
            assert!(impact(ImpactSeed::Row(source, low + current + 1)).is_empty());
        }
        let region = |floor| ImpactSeed::Region(source, moved(None, Some((floor, 1))));
        assert_eq!(impact(region(current)), both);
        assert!(impact(region(absent)).is_empty());
    }
}
