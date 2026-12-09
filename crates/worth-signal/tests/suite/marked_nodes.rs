//! The marked set: [`Graph::marked`] names exactly the live nodes
//! [`Graph::is_current`] calls not current, in node order, and
//! [`Graph::has_marked`] says whether there are any, through declaration,
//! commit, eager and on-demand settlement, removal and slot reuse, forks
//! and cold reopen. A removed node never appears.

use worth_signal::{Batch, FreshNode, Graph, NodeId};

use crate::suite::plant::Plant;
use crate::{serial, stamp};

/// Asserts `expected` is what `graph` marks, in node order, and that
/// every node of `live` is current exactly when it is not expected.
fn assert_marked(graph: &Graph<u64, i64>, live: &[NodeId], expected: &[NodeId]) {
    assert_eq!(graph.marked(), expected);
    assert_eq!(graph.has_marked(), !expected.is_empty());
    for node in live {
        let current = graph.is_current(*node).expect("live node");
        assert_eq!(current, !expected.contains(node), "{node}");
    }
}

fn commit(graph: &mut Graph<u64, i64>, seq: u64, edit: impl FnOnce(&mut Batch<u64, i64>)) {
    let mut batch = Batch::new();
    edit(&mut batch);
    graph.commit(stamp(seq), batch).expect("commit");
}

#[test]
fn the_marked_set_follows_every_change_of_currentness() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let a = graph.add_input(1).expect("a");
    let b = graph.add_input(2).expect("b");
    let sum = graph
        .add(FreshNode::new(move |reads| {
            Ok(reads.get(a)? + reads.get(b)?)
        }))
        .expect("sum");
    let double = FreshNode::new(move |reads| Ok(reads.get(sum)? * 2));
    let double = graph.add(double.lazy()).expect("double");
    let side = graph
        .add(FreshNode::new(move |reads| Ok(reads.get(b)? * 10)))
        .expect("side");
    let live = [a, b, sum, double, side];
    assert_marked(&graph, &live, &[sum, double, side]);

    graph.settle_eager(&serial()).expect("settle");
    assert_marked(&graph, &live, &[double]);
    graph.get(double, &serial()).expect("double");
    assert_marked(&graph, &live, &[]);

    commit(&mut graph, 1, |batch| {
        batch.set(a, 5);
    });
    assert_marked(&graph, &live, &[sum, double]);
    graph.settle_eager(&serial()).expect("settle");
    assert_marked(&graph, &live, &[double]);

    // The dirty `double` is removed: it leaves the set with its slot.
    commit(&mut graph, 2, |batch| {
        batch.set(b, 3).remove(double);
    });
    let live = [a, b, sum, side];
    assert_marked(&graph, &live, &[sum, side]);
    assert!(graph.is_current(double).is_err());
    graph.settle_eager(&serial()).expect("settle");
    assert_marked(&graph, &live, &[]);

    // A node taking the vacated slot is marked under its own id.
    let again = FreshNode::new(move |reads| Ok(reads.get(sum)? * 3));
    let again = graph.add(again.lazy()).expect("again");
    assert_ne!(again, double);
    assert_marked(&graph, &[a, b, sum, side, again], &[again]);
    commit(&mut graph, 3, |batch| {
        batch.remove(again);
    });
    assert_marked(&graph, &live, &[]);
}

#[test]
fn an_eager_node_in_a_dirty_lazy_nodes_slot_is_marked_once() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let a = graph.add_input(1).expect("a");
    let lazy = || FreshNode::new(move |reads| Ok(reads.get(a)? * 2)).lazy();
    let first = graph.add(lazy()).expect("first");
    let second = graph.add(lazy()).expect("second");
    assert_marked(&graph, &[a, first, second], &[first, second]);

    // `second` leaves while `first` keeps the lazy marks alive, and an
    // eager node takes its slot.
    commit(&mut graph, 1, |batch| {
        batch.remove(second);
    });
    let eager = graph
        .add(FreshNode::new(move |reads| Ok(reads.get(a)? + 1)))
        .expect("eager");
    assert_ne!(eager, second);
    let live = [a, first, eager];
    assert_marked(&graph, &live, &[first, eager]);

    graph.settle_eager(&serial()).expect("settle");
    assert_marked(&graph, &live, &[first]);
    commit(&mut graph, 2, |batch| {
        batch.set(a, 3);
    });
    assert_marked(&graph, &live, &[first, eager]);
    graph.settle_eager(&serial()).expect("settle");
    graph.get(first, &serial()).expect("first");
    assert_marked(&graph, &live, &[]);
}

#[test]
fn a_fork_marks_and_clears_apart_from_its_origin() {
    let mut base: Graph<u64, i64> = Graph::new();
    let a = base.add_input(1).expect("a");
    // Readers over several pages of node state, each settled only when read.
    let crowd: Vec<NodeId> = (0..100)
        .map(|at| {
            let reader = FreshNode::new(move |reads| Ok(reads.get(a)? + at));
            base.add(reader.lazy()).expect("reader")
        })
        .collect();
    let live: Vec<NodeId> = std::iter::once(a).chain(crowd.iter().copied()).collect();
    assert_marked(&base, &live, &crowd);
    for reader in &crowd {
        base.get(*reader, &serial()).expect("reader");
    }
    assert_marked(&base, &live, &[]);

    let mut fork = base.clone();
    commit(&mut fork, 1, |batch| {
        batch.set(a, 2);
    });
    assert_marked(&fork, &live, &crowd);
    assert_marked(&base, &live, &[]);

    commit(&mut base, 1, |batch| {
        batch.set(a, 3);
    });
    let (read, unread) = crowd.split_at(50);
    for reader in read {
        base.get(*reader, &serial()).expect("reader");
    }
    assert_marked(&base, &live, unread);
    assert_marked(&fork, &live, &crowd);

    for reader in crowd.iter().rev() {
        fork.get(*reader, &serial()).expect("reader");
    }
    assert_marked(&fork, &live, &[]);
    assert_marked(&base, &live, unread);
}

#[test]
fn hydration_clears_exactly_the_nodes_it_starts() {
    let live = Plant::exporting();
    let mut whole = Plant::reopened(&live, 2);
    whole
        .graph
        .hydrate_settled(live.graph.export_settled())
        .expect("hydrate");
    assert_eq!(whole.graph.marked(), [whole.fetch, whole.served]);

    let mut subset = Plant::reopened(&live, 2);
    let parts = live
        .graph
        .export_settled_nodes([live.rate, live.flag, live.gated]);
    subset.graph.hydrate_settled_subset(parts).expect("hydrate");
    let unhydrated = [
        subset.cell,
        subset.band,
        subset.sum,
        subset.tail,
        subset.fetch,
        subset.served,
    ];
    assert_eq!(subset.graph.marked(), unhydrated);
    assert!(subset.graph.is_current(subset.gated).expect("gated"));
}

#[test]
fn a_long_lived_marked_set_stays_exact_as_it_churns() {
    let mut graph: Graph<u64, i64> = Graph::new();
    let a = graph.add_input(1).expect("a");
    let b = graph.add_input(1).expect("b");
    let crowd: Vec<NodeId> = (0..200)
        .map(|at| {
            let reader = FreshNode::new(move |reads| Ok(reads.get(a)? + at));
            graph.add(reader.lazy()).expect("reader")
        })
        .collect();
    let hot = graph
        .add(FreshNode::new(move |reads| Ok(*reads.get(b)?)))
        .expect("hot");
    let idle = FreshNode::new(move |reads| Ok(*reads.get(b)? * 2));
    let idle = graph.add(idle.lazy()).expect("idle");
    graph.settle_eager(&serial()).expect("settle");
    for reader in crowd.iter().chain([&idle]) {
        graph.get(*reader, &serial()).expect("reader");
    }
    let live: Vec<NodeId> = [a, b, hot, idle]
        .into_iter()
        .chain(crowd.iter().copied())
        .collect();
    assert_marked(&graph, &live, &[]);

    // Most of a wide cone settles one node at a time, last marked first.
    commit(&mut graph, 1, |batch| {
        batch.set(a, 2);
    });
    let (waiting, read) = crowd.split_at(10);
    for reader in read.iter().rev() {
        graph.get(*reader, &serial()).expect("reader");
    }
    assert_marked(&graph, &live, waiting);

    // An eager and a lazy node marked and settled again and again beside
    // the ones waiting: each lazy mark is logged, so the log compacts
    // over and over.
    for seq in 2..240 {
        commit(&mut graph, seq, |batch| {
            batch.set(b, seq as i64);
        });
        let mut expected = waiting.to_vec();
        expected.extend([hot, idle]);
        assert_marked(&graph, &live, &expected);
        graph.settle_eager(&serial()).expect("settle");
        expected.retain(|node| *node != hot);
        assert_marked(&graph, &live, &expected);
        graph.get(idle, &serial()).expect("idle");
        assert_marked(&graph, &live, waiting);
    }
}
