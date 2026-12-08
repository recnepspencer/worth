//! Whole-program fixtures retain the real Authored Signal assembly.
use super::*;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_signal::facade::{
    DependencyEdge, EvaluationContext, NodeId, SignalError, SignalGraph, SignalRuntime,
};

pub fn open_with_authored_programme(
    request: ApplicationHomeRequest,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<WorldHomeFixture, WorldHomeFixtureRefusal> {
    open_authored(request, execution, Some(false))
}

pub(super) fn nodes(graph: &mut SignalGraph, successor: bool) -> NodeId {
    graph.node().on_demand().build();
    let derived = graph.node().on_demand().build();
    if successor {
        // This new input initially takes the old conditional's slot. Its edge
        // must follow it when the declaration reclaims its persisted slot.
        let upstream = graph.node().on_demand().build();
        graph
            .set_dependencies(derived, [DependencyEdge::new(upstream, Aspect::new(0))])
            .unwrap();
    }
    derived
}

fn evaluate(
    derived: NodeId,
    context: &mut EvaluationContext<'_, ()>,
) -> Result<AspectVersion, SignalError> {
    let value = if context.node() != derived {
        31
    } else {
        let upstream = context
            .graph()
            .declared_dependencies_of(derived)?
            .first()
            .map(|edge| (edge.source(), edge.aspect()));
        11 + upstream
            .map(|(node, aspect)| context.read(node, aspect))
            .transpose()?
            .unwrap_or(0)
    };
    Ok(AspectVersion::from_updates([(Aspect::new(0), value)]))
}

pub fn reference_programme_value(execution: &ExecutionRequest<'_, '_>, successor: bool) -> u64 {
    let mut graph = SignalGraph::new();
    let node = nodes(&mut graph, successor);
    let mut memory = SignalRuntime::<(), (), (), (), ()>::build_for::<()>(graph);
    let basis = memory
        .observe_signal_branch_basis(memory.current_branch())
        .unwrap();
    let mut value = None;
    memory
        .advance_signal_branch(*execution, &mut (), &basis, |tx| {
            value = Some(
                tx.target(node)
                    .read(&|ctx: &mut EvaluationContext<'_, ()>| evaluate(node, ctx))?,
            );
            Ok(())
        })
        .unwrap();
    value.unwrap().get(Aspect::new(0))
}

impl WorldHomeFixture {
    pub fn authored_counter_occurrence(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> DurableSignalConditionalDefinitionOccurrence {
        let assembly = self.authored_assembly();
        let node = installed(&assembly).signal_node();
        let signal = assembly.signal_owner();
        let descriptor = signal.source_port().observe(root(&assembly)).unwrap();
        let source = signal
            .read_definition_source(&descriptor, execution)
            .unwrap();
        source
            .conditional_occurrences()
            .find(|row| {
                row.node().index() == node.index() && row.node().generation() == node.generation()
            })
            .unwrap()
    }

    pub fn demand_programme_value(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &ProductBranchObservation,
    ) -> u64 {
        let derived = nodes(&mut SignalGraph::new(), false);
        self.demand_signal_branch(execution, selected.clone(), derived, &|context| {
            evaluate(derived, context)
        })
        .get(Aspect::new(0))
    }

    pub fn authored_programme_overlay<'home>(
        &'home self,
        source: &'home ProductBranchObservation,
    ) -> (DirectorySignalOverlay<'home>, OverlayEntryKey) {
        let (overlay, mut key) = self.authored_conditional_overlay(source);
        key.node_id = nodes(&mut SignalGraph::new(), false);
        (overlay, key)
    }

    pub fn planned_programme_topology(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &worth_runtime_world::facade::ProductBranchObservation,
    ) -> Option<BridgePlannedProgrammeLeg> {
        let assembly = self.authored_assembly();
        let builder = programme_builder(assembly.serving_bridge(), Some(true));
        let mut bindings = Bindings(builder.retain_fresh_authored_bindings(execution).unwrap());
        assembly
            .prepare_authored_programme_handoff(
                &builder,
                &mut bindings,
                selected.basis().signal_basis(),
                execution,
            )
            .unwrap()
            .topology()
            .cloned()
    }

    pub fn selects_programme_topology(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        topology: &BridgePlannedProgrammeLeg,
    ) -> bool {
        let assembly = self.authored_assembly();
        let signal = assembly.signal_owner();
        let descriptor = signal.source_port().observe(root(&assembly)).unwrap();
        let authored = signal
            .read_definition_source(&descriptor, execution)
            .unwrap();
        topology.selects(&authored)
    }

    pub fn prepare_programme_signal_leg(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        selected: &worth_runtime_world::facade::ProductBranchObservation,
        topology: &BridgePlannedProgrammeLeg,
    ) -> BridgePreparedAuthoredSignalLeg {
        self.authored_assembly()
            .prepare_recorded_signal_leg(
                execution,
                &BridgePlannedSignalLeg::Programme(topology.clone()),
                selected.basis().signal_basis(),
            )
            .unwrap()
    }
}
