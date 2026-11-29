use std::any::Any;
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_signal::facade::adapters::NodeContract;
use worth_signal::facade::core::DependencyEdge;
use worth_signal::facade::runtime::{mark_dirty_batch, ChangeBatch};
use worth_signal::facade::{
    Aspect, AspectMask, AspectVersion, ChangedRegion, KeyedRecipe, NodeEvaluationResult, NodeId,
    NodeState, OutputEquivalencePolicy, PartitionSubscription, SignalError, SignalGraph,
};

const INPUT: Aspect = Aspect::new(0);
const OUTPUT: Aspect = Aspect::new(1);
use std::sync::{Mutex, PoisonError, Weak};

mod commit_delivery;
mod registry;
mod work_observation;
pub use work_observation::observe_scoped_recipe_edits_for_test;
mod relational_scope;
pub use registry::BridgeScopedRecipeOwner;
pub(crate) use registry::ScopedRecipeRegistry;
pub use relational_scope::BridgeRelationalRecipeScope;

/// A disposable recipe family over externally observed, record-local facts.
pub struct BridgeScopedRecipe {
    graph: Weak<Mutex<RecipeGraph>>,
    _registration: Option<registry::RecipeRegistration>,
    _standalone: Option<Arc<Mutex<RecipeGraph>>>,
    identity: Arc<()>,
}

struct RecipeGraph {
    graph: SignalGraph,
    source: NodeId,
    nodes: BTreeSet<NodeId>,
    usable: bool,
}

/// An index into a single recipe's currently registered keys.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct BridgeScopedRecipeAddress(NodeId);

pub struct BridgeScopedRecipeKey<Value> {
    node: NodeId,
    graph: Arc<()>,
    input: Option<BridgeScopedRecipeInput>,
    output: Arc<Value>,
}

/// Exact host input binding retained with the recipe that consumed it.
pub struct BridgeScopedRecipeInput(Box<dyn Any + Send + Sync>);

impl BridgeScopedRecipeInput {
    pub fn capture<Input: Eq + Send + Sync + 'static>(input: Input) -> Self {
        Self(Box::new(input))
    }
}

pub struct BridgeScopedRecipeOutput<'key, Value> {
    key: &'key mut BridgeScopedRecipeKey<Value>,
    replacement: Option<Value>,
}

impl<Value> BridgeScopedRecipeKey<Value> {
    pub fn address(&self) -> BridgeScopedRecipeAddress {
        BridgeScopedRecipeAddress(self.node)
    }

    pub fn has_input_binding(&self) -> bool {
        self.input.is_some()
    }

    pub fn matches_input<Input: Eq + Send + Sync + 'static>(&self, input: &Input) -> bool {
        self.input
            .as_ref()
            .and_then(|binding| binding.0.downcast_ref::<Input>())
            == Some(input)
    }

    /// The retained payload for budgeting, including while it awaits refresh.
    pub fn retained_output(&self) -> &Arc<Value> {
        &self.output
    }

    pub fn prepare_output(&mut self, incoming: Value) -> BridgeScopedRecipeOutput<'_, Value>
    where
        Value: Eq,
    {
        let replacement = (self.output.as_ref() != &incoming).then_some(incoming);
        BridgeScopedRecipeOutput {
            key: self,
            replacement,
        }
    }
}

impl<Value> BridgeScopedRecipeOutput<'_, Value> {
    pub fn selected_output(&self) -> &Value {
        self.replacement
            .as_ref()
            .unwrap_or(self.key.output.as_ref())
    }
}

pub struct BridgeScopedRecipeInvalidation {
    graph: Arc<()>,
    targets: BTreeSet<NodeId>,
}

impl BridgeScopedRecipeInvalidation {
    pub fn addresses(&self) -> impl Iterator<Item = BridgeScopedRecipeAddress> + '_ {
        self.targets.iter().copied().map(BridgeScopedRecipeAddress)
    }

    pub fn targets<Value>(&self, key: &BridgeScopedRecipeKey<Value>) -> bool {
        Arc::ptr_eq(&key.graph, &self.graph) && self.targets.contains(&key.node)
    }
}

impl BridgeScopedRecipe {
    /// Create a standalone projection graph for host-supplied invalidations.
    /// Home-managed projections attach through RuntimeBridge.
    pub fn new() -> Result<Self, SignalError> {
        let graph = Arc::new(Mutex::new(RecipeGraph::new()?));
        Ok(Self {
            graph: Arc::downgrade(&graph),
            _registration: None,
            _standalone: Some(graph),
            identity: Arc::new(()),
        })
    }

    fn with_graph<T>(
        &self,
        operation: impl FnOnce(&mut RecipeGraph) -> Result<T, SignalError>,
    ) -> Result<T, SignalError> {
        let graph = self
            .graph
            .upgrade()
            .ok_or_else(|| SignalError::invalid_input("scoped recipe owner stopped"))?;
        let mut graph = graph.lock().unwrap_or_else(PoisonError::into_inner);
        if !graph.usable {
            return Err(SignalError::invalid_input(
                "scoped recipe requires a refresh",
            ));
        }
        operation(&mut graph)
    }

    pub fn scope_interning_growth(&self, scopes: &[PartitionSubscription]) -> Option<usize> {
        self.with_graph(|state| Ok(state.graph.scope_interning_growth(scopes)))
            .ok()
            .flatten()
    }

    pub fn insert<Value>(
        &mut self,
        scopes: Vec<PartitionSubscription>,
        input: Option<BridgeScopedRecipeInput>,
        output: Arc<Value>,
    ) -> Result<BridgeScopedRecipeKey<Value>, SignalError> {
        let node = self.with_graph(|state| state.insert(scopes))?;
        work_observation::record(|edits| edits.inserted += 1);
        Ok(BridgeScopedRecipeKey {
            node,
            graph: self.identity.clone(),
            input,
            output,
        })
    }

    /// Retire this key's Signal node and its scoped subscriptions.
    pub fn remove_key<Value>(
        &mut self,
        key: &BridgeScopedRecipeKey<Value>,
    ) -> Result<(), SignalError> {
        self.check_key(&key.graph)?;
        self.with_graph(|state| {
            state.graph.unregister_node(key.node)?;
            state.nodes.remove(&key.node);
            work_observation::record(|edits| edits.removed += 1);
            Ok(())
        })
    }

    /// Copy the subscriptions retained on this key's Signal node.
    pub fn subscriptions<Value>(
        &self,
        key: &BridgeScopedRecipeKey<Value>,
    ) -> Result<Vec<PartitionSubscription>, SignalError> {
        self.check_key(&key.graph)?;
        self.with_graph(|state| {
            Ok(state
                .graph
                .dependencies_of(key.node)?
                .iter()
                .filter_map(DependencyEdge::scope_ref)
                .cloned()
                .collect())
        })
    }

    pub fn settle<Value>(
        &mut self,
        output: BridgeScopedRecipeOutput<'_, Value>,
        scopes: Vec<PartitionSubscription>,
    ) -> Result<Arc<Value>, SignalError> {
        self.check_key(&output.key.graph)?;
        self.with_graph(|state| {
            state.evaluate(output.key.node, scopes, output.replacement.is_none())
        })?;
        work_observation::record(|edits| edits.settled += 1);
        if let Some(value) = output.replacement {
            output.key.output = Arc::new(value);
        }
        Ok(Arc::clone(&output.key.output))
    }

    pub fn is_current<Value>(&self, key: &BridgeScopedRecipeKey<Value>) -> bool {
        self.check_key(&key.graph).is_ok()
            && self
                .with_graph(|state| state.graph.get_state(key.node))
                .is_ok_and(|state| state == NodeState::Clean)
    }

    pub fn prepare(
        &self,
        changes: impl IntoIterator<Item = ChangedRegion>,
        maximum_work: usize,
    ) -> Result<(BridgeScopedRecipeInvalidation, usize), SignalError> {
        let mut remaining = maximum_work;
        let matched = self.prepare_admitted(changes, |work| {
            remaining = remaining.checked_sub(work).ok_or_else(|| {
                SignalError::invalid_input("scoped recipe invalidation work exhausted")
            })?;
            Ok(())
        })?;
        Ok((matched, maximum_work - remaining))
    }

    /// Match a delivered change set independently of later publications.
    pub fn prepare_admitted(
        &self,
        changes: impl IntoIterator<Item = ChangedRegion>,
        mut admit: impl FnMut(usize) -> Result<(), SignalError>,
    ) -> Result<BridgeScopedRecipeInvalidation, SignalError> {
        let targets = self.with_graph(|state| {
            state
                .graph
                .scoped_recompute_targets(state.source, INPUT, changes, &mut admit)
        })?;
        Ok(BridgeScopedRecipeInvalidation {
            graph: self.identity.clone(),
            targets,
        })
    }

    pub fn apply(&mut self, prepared: BridgeScopedRecipeInvalidation) -> Result<(), SignalError> {
        self.check_key(&prepared.graph)?;
        self.with_graph(|state| state.invalidate(prepared.targets))
    }

    fn check_key(&self, identity: &Arc<()>) -> Result<(), SignalError> {
        if Arc::ptr_eq(&self.identity, identity) {
            Ok(())
        } else {
            Err(SignalError::invalid_input("foreign scoped recipe key"))
        }
    }
}

impl RecipeGraph {
    fn new() -> Result<Self, SignalError> {
        let mut graph = SignalGraph::for_observed_projections();
        let source = graph
            .node()
            .produces_aspects(AspectMask::from_aspect(INPUT))
            .build();
        graph.publish_observed_projection(source, [], AspectVersion::default())?;
        Ok(Self {
            graph,
            source,
            nodes: BTreeSet::new(),
            usable: true,
        })
    }

    fn insert(&mut self, scopes: Vec<PartitionSubscription>) -> Result<NodeId, SignalError> {
        let node = self
            .graph
            .node()
            .with_contract(
                NodeContract::wildcard()
                    .with_reads(AspectMask::from_aspect(INPUT))
                    .with_produces(AspectMask::from_aspect(OUTPUT))
                    .with_output_equivalence(&OutputEquivalencePolicy::ExactAspectVersion),
            )
            .build();
        if let Err(error) = self.evaluate(node, scopes, false) {
            self.graph.unregister_node(node)?;
            return Err(error);
        }
        self.nodes.insert(node);
        Ok(node)
    }

    fn evaluate(
        &mut self,
        node: NodeId,
        scopes: Vec<PartitionSubscription>,
        equivalent: bool,
    ) -> Result<(), SignalError> {
        let prior = self.graph.node_aspect_version(node)?;
        let version = if equivalent {
            prior
        } else {
            let next = prior.get(OUTPUT).checked_add(1).ok_or_else(|| {
                SignalError::invalid_input("scoped recipe output version exhausted")
            })?;
            prior.with(OUTPUT, next)
        };
        let observed = scopes
            .into_iter()
            .map(|scope| DependencyEdge::with_partition_scope(self.source, INPUT, scope));
        self.graph.publish_observed_keyed_projection(
            node,
            KeyedRecipe::new(
                "bridge.scoped-observation",
                format!("{}:{}", node.index(), node.generation()),
            ),
            observed,
            NodeEvaluationResult::from_version(version),
        )?;
        if self.graph.get_state(node)? != NodeState::Clean
            || self.graph.node_aspect_version(node)? != version
        {
            return Err(SignalError::internal(
                "scoped recipe did not settle its output",
            ));
        }
        Ok(())
    }

    fn invalidate(&mut self, targets: impl IntoIterator<Item = NodeId>) -> Result<(), SignalError> {
        let batch = ChangeBatch::from_sources(
            targets
                .into_iter()
                .filter(|node| self.nodes.contains(node))
                .map(|node| (node, OUTPUT)),
        );
        mark_dirty_batch(&mut self.graph, &batch)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
