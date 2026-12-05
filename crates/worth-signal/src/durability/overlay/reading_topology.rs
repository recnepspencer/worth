//! The authored Signal nodes bound to a persistent reading.
use crate::data::aspect::Aspect;
use crate::data::dependency::DependencyEdge;
use crate::data::error::SignalError;
use crate::data::graph::SignalGraph;
use crate::data::handle::NodeId;

/// A reading's authored dependencies are in dependency-first order. Its last
/// node is the selected output. Each preceding node must feed that output.
#[derive(Clone, Copy)]
pub struct SignalReadingTopology {
    dependencies: &'static [&'static [usize]],
}

impl SignalReadingTopology {
    pub const fn new(dependencies: &'static [&'static [usize]]) -> Self {
        Self { dependencies }
    }

    pub fn dependencies(self) -> &'static [&'static [usize]] {
        self.dependencies
    }

    /// Lower the topology once into the installing owner's graph. The layout
    /// is checked before it can add any graph nodes.
    pub fn install(self, graph: &mut SignalGraph) -> Result<InstalledSignalReading, SignalError> {
        let count = self.dependencies.len();
        if count == 0 || count > super::page::MAX_ROWS {
            return Err(SignalError::invalid_input(
                "invalid Signal reading node count",
            ));
        }
        let mut needed = vec![false; count];
        needed[count - 1] = true;
        for (node, dependencies) in self.dependencies.iter().enumerate().rev() {
            if !needed[node]
                || dependencies.iter().any(|&source| source >= node)
                || dependencies.windows(2).any(|pair| pair[0] >= pair[1])
            {
                return Err(SignalError::invalid_input(
                    "Signal reading dependencies must be ordered and reach its output",
                ));
            }
            for &source in *dependencies {
                needed[source] = true;
            }
        }
        let mut nodes = Vec::with_capacity(count);
        for dependencies in self.dependencies {
            let node = graph.node().on_demand().output_identity().build();
            graph.set_dependencies(
                node,
                dependencies
                    .iter()
                    .map(|&source| DependencyEdge::new(nodes[source], Aspect::new(0))),
            )?;
            nodes.push(node);
        }
        Ok(InstalledSignalReading {
            topology: self,
            nodes: nodes.into_boxed_slice(),
        })
    }
}

/// A topology lowered by the installing graph. Serving owners re-admit its
/// node occurrences against the selected branch before opening an overlay.
pub struct InstalledSignalReading {
    topology: SignalReadingTopology,
    nodes: Box<[NodeId]>,
}

impl InstalledSignalReading {
    pub fn nodes(&self) -> &[NodeId] {
        &self.nodes
    }

    pub fn dependencies(&self) -> &'static [&'static [usize]] {
        self.topology.dependencies()
    }

    pub(crate) fn validate_graph(&self, graph: &SignalGraph) -> Result<(), SignalError> {
        for (&node, dependencies) in self.nodes.iter().zip(self.topology.dependencies) {
            let edges = graph.dependencies_of(node)?;
            if edges.len() != dependencies.len()
                || edges.iter().zip(*dependencies).any(|(edge, &source)| {
                    edge.source() != self.nodes[source]
                        || edge.aspect() != Aspect::new(0)
                        || edge.scope_ref().is_some()
                })
            {
                return Err(SignalError::invalid_input(
                    "Signal reading belongs to a different topology",
                ));
            }
            if matches!(
                graph.node_condition(node)?,
                crate::data::node::EvaluationCondition::VolatileInput(_)
            ) {
                return Err(SignalError::invalid_input(
                    "volatile input in persistent Signal reading",
                ));
            }
        }
        Ok(())
    }
}
