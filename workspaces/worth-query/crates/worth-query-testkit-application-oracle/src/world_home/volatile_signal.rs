//! Authored graph and exact World handoffs for the live sample court.
use super::{definition, open_definition, WorldHomeFixture, WorldHomeFixtureRefusal};
use worth_execution::ExecutionRequest;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_signal::facade::{
    durability::{DisclosureScopeKey, InputDependencyDigest, OverlayEntryKey, SchemaVersionDigest},
    Aspect, AspectVersion, ClockAdvanceRequest, ClockDomain, ClockTick, DependencyEdge, NodeId,
    ReadyTemporalWake, ScheduledTemporalWake, SignalGraph, SignalRuntime, TemporalDuration,
    VolatileInputValue,
};
use worth_store_application::ApplicationHomeRequest;

const ASPECT: Aspect = Aspect::new(0);

pub struct VolatileSignalFixture {
    pub world: WorldHomeFixture,
    input: NodeId,
    left: NodeId,
    right: NodeId,
    joined: NodeId,
    steady: NodeId,
}

impl VolatileSignalFixture {
    pub fn open(
        request: ApplicationHomeRequest,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, WorldHomeFixtureRefusal> {
        let mut graph = SignalGraph::new();
        let input = graph
            .node()
            .volatile_input(TemporalDuration::temporal_duration(5).unwrap());
        let left = graph.node().build();
        let right = graph.node().build();
        let joined = graph.node().build();
        let steady = graph.node().build();
        graph
            .set_dependencies(
                joined,
                [
                    DependencyEdge::new(left, ASPECT),
                    DependencyEdge::new(right, ASPECT),
                ],
            )
            .unwrap();
        let signal = Box::new(SignalRuntime::build_for::<()>(graph));
        let world = open_definition(
            request,
            execution,
            definition::authored_with_signal(64, signal),
        )?;
        Ok(Self {
            world,
            input,
            left,
            right,
            joined,
            steady,
        })
    }

    pub fn update(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &ProductBranchObservation,
        value: u64,
    ) -> ScheduledTemporalWake {
        self.world
            .home
            .update_volatile_signal_input(execution, branch, self.input, value)
            .unwrap()
    }

    pub fn take_wake(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: &ProductBranchObservation,
        tick: u64,
    ) -> Option<ReadyTemporalWake> {
        let advance =
            ClockAdvanceRequest::new(ClockDomain::MonotonicExecution, ClockTick::new(tick));
        self.world
            .home
            .take_volatile_signal_wake(execution, branch, self.input, advance)
            .unwrap()
    }

    pub fn sample(&self, branch: &ProductBranchObservation) -> Option<u64> {
        match self
            .world
            .home
            .standalone_signal_source()
            .unwrap()
            .volatile_input(branch.basis().signal_basis(), self.input)
            .unwrap()
        {
            VolatileInputValue::Absent => None,
            VolatileInputValue::Present(value) => Some(value),
        }
    }

    pub fn demand(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        branch: ProductBranchObservation,
    ) -> u64 {
        let [input, left, right, joined] = [self.input, self.left, self.right, self.joined];
        self.world
            .demand_signal_branch(execution, branch, joined, &|ctx| {
                let value = if ctx.node() == joined {
                    let left = ctx.read(left, ASPECT)?;
                    let right = ctx.read(right, ASPECT)?;
                    assert_eq!(left, right, "mixed generations reached the derived join");
                    left + right
                } else {
                    assert!(ctx.node() == left || ctx.node() == right);
                    // Capture this input dynamically to exercise the live
                    // dependency graph even when no edge was authored.
                    match ctx.read_volatile_input(input)? {
                        VolatileInputValue::Absent => 1,
                        VolatileInputValue::Present(value) => value + 1,
                    }
                };
                Ok(AspectVersion::from_updates([(ASPECT, value)]))
            })
            .get(ASPECT)
    }

    pub fn overlay_keys(&self, schema_version: SchemaVersionDigest) -> [OverlayEntryKey; 3] {
        [self.input, self.joined, self.steady].map(|node_id| OverlayEntryKey {
            node_id,
            input_dependency_digest: InputDependencyDigest::from_inputs(&[]).unwrap(),
            disclosure_scope_key: DisclosureScopeKey(CanonicalDigestId::new([1; 32])),
            schema_version_digest: schema_version,
        })
    }
}
