//! `SignalRuntime::read` settles the target's whole dependency closure, every
//! member as a direct target, and repeats until a pass executes nothing. A
//! closure whose members are all clean needs no planner pass.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_signal::facade::adapters::ContextRequirement;
use worth_signal::facade::core::{mark_dirty, NodeState};
use worth_signal::facade::{
    Aspect, AspectVersion, DependencyEdge, EvaluationContext, NodeId, SignalError, SignalGraph,
    SignalRuntime,
};

mod differential;

const ASPECT: Aspect = Aspect::new(0);

#[derive(Default)]
struct Inputs {
    source_value: u64,
    reads: BTreeMap<NodeId, Vec<NodeId>>,
    calls: BTreeMap<NodeId, u64>,
}

type SharedInputs = Arc<Mutex<Inputs>>;

struct World {
    runtime: SignalRuntime<(), (), (), (), ()>,
    inputs: SharedInputs,
    source: NodeId,
}

/// Each node's version is `1 + sum(upstream versions)`, except the source,
/// whose version is the shared source value.
fn evaluator(
    inputs: SharedInputs,
    source: NodeId,
) -> impl Fn(&mut EvaluationContext<'_, ()>) -> Result<AspectVersion, SignalError> + Sync {
    move |view| {
        let node = view.node();
        let (base, reads) = {
            let mut inputs = inputs.lock().expect("inputs mutex poisoned");
            *inputs.calls.entry(node).or_insert(0) += 1;
            let base = if node == source {
                inputs.source_value
            } else {
                1
            };
            (base, inputs.reads.get(&node).cloned().unwrap_or_default())
        };
        let mut value = base;
        for upstream in reads {
            value += view.read_aspect_version(upstream, ASPECT)?.get(ASPECT);
        }
        Ok(AspectVersion::from_updates([(ASPECT, value)]))
    }
}

impl World {
    fn new(graph: SignalGraph, source: NodeId, reads: &[(NodeId, &[NodeId])]) -> Self {
        let inputs = Inputs {
            source_value: 10,
            reads: reads
                .iter()
                .map(|(node, upstreams)| (*node, upstreams.to_vec()))
                .collect(),
            calls: BTreeMap::new(),
        };
        Self {
            runtime: SignalRuntime::builder(graph).with_kernel_defaults().build(),
            inputs: Arc::new(Mutex::new(inputs)),
            source,
        }
    }

    fn read(&mut self, node: NodeId) -> Result<u64, SignalError> {
        let evaluator = evaluator(self.inputs.clone(), self.source);
        Ok(self.runtime.read(node, &(), &evaluator)?.get(ASPECT))
    }

    fn calls(&self, node: NodeId) -> u64 {
        let inputs = self.inputs.lock().expect("inputs mutex poisoned");
        inputs.calls.get(&node).copied().unwrap_or(0)
    }

    fn state(&self, node: NodeId) -> NodeState {
        self.runtime.graph().get_state(node).unwrap()
    }

    fn version(&self, node: NodeId) -> u64 {
        self.runtime
            .graph()
            .node_aspect_version(node)
            .unwrap()
            .get(ASPECT)
    }

    /// Changes the source without evaluating, so invalidation has advanced
    /// only one level when the next read arrives.
    fn change_source(&mut self, value: u64) {
        self.inputs
            .lock()
            .expect("inputs mutex poisoned")
            .source_value = value;
        mark_dirty(self.runtime.graph_mut(), self.source, ASPECT).unwrap();
    }
}

fn depend(graph: &mut SignalGraph, node: NodeId, sources: &[NodeId]) {
    graph
        .set_dependencies(
            node,
            sources
                .iter()
                .map(|source| DependencyEdge::new(*source, ASPECT)),
        )
        .unwrap();
}

/// source -> near -> far -> target.
fn chain() -> (World, [NodeId; 4]) {
    let mut graph = SignalGraph::new();
    let source = graph.node().build();
    let near = graph.node().build();
    let far = graph.node().build();
    let target = graph.node().build();
    depend(&mut graph, near, &[source]);
    depend(&mut graph, far, &[near]);
    depend(&mut graph, target, &[far]);
    let world = World::new(
        graph,
        source,
        &[(near, &[source]), (far, &[near]), (target, &[far])],
    );
    (world, [source, near, far, target])
}

#[test]
fn read_settles_a_dirty_ancestor_above_a_clean_target() {
    let (mut world, [source, near, far, target]) = chain();
    assert_eq!(world.read(target).unwrap(), 13);

    world.change_source(20);
    assert_eq!(
        world.state(target),
        NodeState::Clean,
        "only the ancestor is unsettled"
    );
    assert_ne!(world.state(source), NodeState::Clean);

    assert_eq!(world.read(target).unwrap(), 23);
    for node in [source, near, far, target] {
        assert_eq!(world.calls(node), 2, "{node} recomputes once");
        assert_eq!(world.state(node), NodeState::Clean);
    }
}

#[test]
fn read_of_a_settled_closure_evaluates_nothing() {
    let (mut world, [source, near, far, target]) = chain();
    assert_eq!(world.read(target).unwrap(), 13);

    assert_eq!(world.read(target).unwrap(), 13);
    assert_eq!(world.read(near).unwrap(), 11);
    for node in [source, near, far, target] {
        assert_eq!(world.calls(node), 1, "{node} was already current");
    }
}

#[test]
fn read_settles_a_dependency_its_evaluation_discovers() {
    let mut graph = SignalGraph::new();
    let source = graph.node().build();
    let late = graph.node().on_demand().build();
    let target = graph.node().build();
    depend(&mut graph, target, &[source]);
    let mut world = World::new(graph, source, &[(target, &[source]), (late, &[source])]);
    assert_eq!(world.read(target).unwrap(), 11);
    assert_eq!(world.calls(late), 0);

    // The next evaluation also reads `late`, which has never been evaluated.
    world
        .inputs
        .lock()
        .expect("inputs mutex poisoned")
        .reads
        .insert(target, vec![source, late]);
    world.change_source(20);

    assert_eq!(world.read(target).unwrap(), 1 + 20 + 21);
    assert_eq!(world.calls(late), 1);
    assert_eq!(world.state(late), NodeState::Clean);
    assert_eq!(world.state(target), NodeState::Clean);
}

#[test]
fn read_refuses_a_relational_snapshot_member_before_evaluating_the_closure() {
    let mut graph = SignalGraph::new();
    let source = graph.node().build();
    let relational = graph
        .node()
        .requires_context(ContextRequirement::RelationalSnapshot)
        .build();
    let target = graph.node().build();
    depend(&mut graph, target, &[source, relational]);
    let mut world = World::new(graph, source, &[(target, &[source, relational])]);

    let error = world.read(target).unwrap_err();

    assert!(matches!(
        error,
        SignalError::ContractViolation {
            node,
            requirement: ContextRequirement::RelationalSnapshot,
        } if node == relational
    ));
    assert_eq!(world.calls(source), 0, "refusal precedes every evaluation");
    assert_eq!(world.calls(target), 0);
}
