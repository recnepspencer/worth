//! Differential oracle: `read` reaches the same graph as settling each member
//! of the requested closure as its own single-target plan, in dependency
//! order, until a pass executes nothing (the previous read algorithm).

use worth_signal::facade::core::NodeState;
use worth_signal::facade::RunMode as EvaluationRequestMode;
use worth_signal::facade::{NodeId, SignalGraph};

use super::{depend, evaluator, World};

/// source -> {left (on-demand), right} -> join (on-demand) -> target.
fn diamond() -> (World, [NodeId; 5]) {
    let mut graph = SignalGraph::new();
    let source = graph.node().build();
    let left = graph.node().on_demand().build();
    let right = graph.node().build();
    let join = graph.node().on_demand().build();
    let target = graph.node().build();
    depend(&mut graph, left, &[source]);
    depend(&mut graph, right, &[source]);
    depend(&mut graph, join, &[left, right]);
    depend(&mut graph, target, &[join]);
    let world = World::new(
        graph,
        source,
        &[
            (left, &[source]),
            (right, &[source]),
            (join, &[left, right]),
            (target, &[join]),
        ],
    );
    (world, [source, left, right, join, target])
}

fn settle_member_by_member(world: &mut World, order: &[NodeId]) {
    let evaluator = evaluator(world.inputs.clone(), world.source);
    for _ in 0..=order.len() {
        let (mut scheduled, mut executed) = (0, 0);
        for &node in order {
            let report = world
                .runtime
                .evaluate_with_plan(node, &(), &evaluator, EvaluationRequestMode::Default)
                .unwrap();
            scheduled += report.task_count;
            executed += report.tasks_executed;
        }
        if scheduled == 0 || executed == 0 {
            return;
        }
    }
    panic!("reference settlement did not converge");
}

fn observed(world: &World, nodes: &[NodeId]) -> Vec<(u64, NodeState, u64)> {
    nodes
        .iter()
        .map(|&node| (world.version(node), world.state(node), world.calls(node)))
        .collect()
}

#[test]
fn read_matches_member_by_member_settlement_of_the_requested_closure() {
    let (mut fast, nodes) = diamond();
    let (mut reference, _) = diamond();
    let target = nodes[4];
    // Same value twice exercises unchanged-output suppression downstream.
    for value in [None, Some(20), Some(20), Some(7)] {
        if let Some(value) = value {
            fast.change_source(value);
            reference.change_source(value);
        }
        fast.read(target).unwrap();
        settle_member_by_member(&mut reference, &nodes);
        assert_eq!(
            observed(&fast, &nodes),
            observed(&reference, &nodes),
            "{value:?}"
        );
    }
}
