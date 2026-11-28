use std::any::Any;
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_signal::facade::core::DependencyEdge;
use worth_signal::facade::runtime::{mark_dirty_batch, ChangeBatch};
use worth_signal::facade::{
    Aspect, AspectMask, AspectVersion, ChangedRegion, KeyedRecipe, KeyedRecipeInstance,
    NodeEvaluationResult, NodeId, NodeState, OutputEquivalencePolicy, PartitionSubscription,
    Recipe, RecipeInstance, SignalError, SignalGraph, SignalRuntime, SignalRuntimePolicy,
};

const INPUT: Aspect = Aspect::new(0);
const OUTPUT: Aspect = Aspect::new(1);
const FAMILY: &str = "relational-projection";

type Runtime = SignalRuntime<(), (), (), ()>;

/// A disposable recipe family over externally observed, record-local facts.
/// The host admits the source read and supplies its scopes and output equality.
pub struct BridgeScopedRecipe {
    runtime: Runtime,
    recipe: RecipeInstance<(), ()>,
    graph: Arc<()>,
    source: NodeId,
    next_slot: usize,
}

pub struct BridgeScopedRecipeKey<Value> {
    recipe: KeyedRecipe,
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
    pub fn targets<Value>(&self, key: &BridgeScopedRecipeKey<Value>) -> bool {
        Arc::ptr_eq(&key.graph, &self.graph) && self.targets.contains(&key.node)
    }
}

impl BridgeScopedRecipe {
    pub fn scope_interning_growth(&self, scopes: &[PartitionSubscription]) -> Option<usize> {
        self.runtime.graph().scope_interning_growth(scopes)
    }

    pub fn new() -> Result<Self, SignalError> {
        let mut runtime = SignalRuntime::builder(SignalGraph::new())
            .with_kernel_defaults()
            .runtime_policy(SignalRuntimePolicy::operational())
            .build();
        let source = runtime
            .define(
                Recipe::new("relational-scope", (), ()).produces(AspectMask::from_aspect(INPUT)),
            )?
            .keyed("source")
            .publish_observed_output(&mut runtime, [], AspectVersion::default())?;
        let mut definition = Recipe::new(FAMILY, (), ())
            .reads(AspectMask::from_aspect(INPUT))
            .produces(AspectMask::from_aspect(OUTPUT));
        definition.contract = definition
            .contract
            .with_output_equivalence(&OutputEquivalencePolicy::ExactAspectVersion);
        let recipe = runtime.define(definition)?;
        Ok(Self {
            runtime,
            recipe,
            graph: Arc::new(()),
            source,
            next_slot: 0,
        })
    }

    pub fn insert<Value>(
        &mut self,
        scopes: Vec<PartitionSubscription>,
        input: Option<BridgeScopedRecipeInput>,
        output: Arc<Value>,
    ) -> Result<BridgeScopedRecipeKey<Value>, SignalError> {
        let slot = self.next_slot;
        self.next_slot = slot
            .checked_add(1)
            .ok_or_else(|| SignalError::invalid_input("scoped recipe key space exhausted"))?;
        let instance: KeyedRecipeInstance<'_, (), ()> = self.recipe.keyed(slot.to_string());
        let key = BridgeScopedRecipeKey {
            recipe: instance.metadata(),
            node: instance.node(&mut self.runtime),
            graph: Arc::clone(&self.graph),
            input,
            output,
        };
        self.evaluate_key(&key, scopes, false)?;
        Ok(key)
    }

    pub fn settle<Value>(
        &mut self,
        output: BridgeScopedRecipeOutput<'_, Value>,
        scopes: Vec<PartitionSubscription>,
    ) -> Result<Arc<Value>, SignalError> {
        self.evaluate_key(output.key, scopes, output.replacement.is_none())?;
        if let Some(value) = output.replacement {
            output.key.output = Arc::new(value);
        }
        Ok(Arc::clone(&output.key.output))
    }

    fn evaluate_key<Value>(
        &mut self,
        key: &BridgeScopedRecipeKey<Value>,
        scopes: Vec<PartitionSubscription>,
        equivalent: bool,
    ) -> Result<(), SignalError> {
        let graph = self.runtime.graph();
        if !Arc::ptr_eq(&key.graph, &self.graph) {
            return Err(SignalError::invalid_input("foreign scoped recipe key"));
        }
        let prior = graph.node_aspect_version(key.node)?;
        let version = if equivalent {
            prior
        } else {
            let next = prior.get(OUTPUT).checked_add(1).ok_or_else(|| {
                SignalError::invalid_input("scoped recipe output version exhausted")
            })?;
            prior.with(OUTPUT, next)
        };
        let source = self.source;
        let observed = scopes
            .into_iter()
            .map(|scope| DependencyEdge::with_partition_scope(source, INPUT, scope));
        self.recipe
            .keyed(key.recipe.key.clone())
            .publish_observed_output(
                &mut self.runtime,
                observed,
                NodeEvaluationResult::from_version(version),
            )?;
        if !self.is_current(key) || self.runtime.graph().node_aspect_version(key.node)? != version {
            return Err(SignalError::internal(
                "scoped recipe did not settle its output",
            ));
        }
        Ok(())
    }

    pub fn is_current<Value>(&self, key: &BridgeScopedRecipeKey<Value>) -> bool {
        let graph = self.runtime.graph();
        Arc::ptr_eq(&key.graph, &self.graph)
            && matches!(graph.get_state(key.node), Ok(NodeState::Clean))
    }

    pub fn prepare(
        &self,
        changes: impl IntoIterator<Item = ChangedRegion>,
        maximum_work: usize,
    ) -> Result<(BridgeScopedRecipeInvalidation, usize), SignalError> {
        let mut remaining = maximum_work;
        let targets = self.runtime.graph().scoped_recompute_targets(
            self.source,
            INPUT,
            changes,
            &mut |work| {
                remaining = remaining.checked_sub(work).ok_or_else(|| {
                    SignalError::invalid_input("scoped recipe invalidation work exhausted")
                })?;
                Ok(())
            },
        )?;
        let graph = Arc::clone(&self.graph);
        Ok((
            BridgeScopedRecipeInvalidation { graph, targets },
            maximum_work - remaining,
        ))
    }

    pub fn apply(&mut self, prepared: BridgeScopedRecipeInvalidation) -> Result<(), SignalError> {
        if !Arc::ptr_eq(&prepared.graph, &self.graph) {
            return Err(SignalError::invalid_input(
                "foreign scoped recipe invalidation",
            ));
        }
        if !prepared.targets.is_empty() {
            let batch =
                ChangeBatch::from_sources(prepared.targets.into_iter().map(|node| (node, OUTPUT)));
            mark_dirty_batch(self.runtime.graph_mut(), &batch)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
