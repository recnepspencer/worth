use super::*;
use crate::data::comparator::TierPolicyResolver;
use crate::data::dependency::{CanonicalDependencies, DependencyEdge};
use crate::logic::evaluation::{
    apply_prepared_evaluation_after_dependencies_with_policy, EvaluationWork,
};
use crate::logic::prepared::{PreparedEvaluation, PreparedKeyedContext};

impl<T: Copy + Ord> DefinedKeyedComputation<'_, T, ()> {
    /// Publish a host-observed output into a standalone recipe with no
    /// evaluator. The host owns observation, work admission and result
    /// custody. Signal installs its read set and settles output equivalence.
    pub fn publish_observed_output<D, I, E, Ctx>(
        &self,
        runtime: &mut SignalRuntime<D, I, E, Ctx, T>,
        dependencies: impl IntoIterator<Item = DependencyEdge>,
        output: impl crate::data::output::IntoNodeEvaluationResult,
    ) -> Result<NodeId, SignalError>
    where
        D: Copy + Ord + std::fmt::Debug + 'static,
        I: Copy + Ord,
    {
        if runtime.owner_services.is_sealed() {
            return Err(SignalError::invalid_input(
                "observed output requires a standalone Signal recipe",
            ));
        }
        let node = self.node(runtime);
        apply_observed_output(
            &mut runtime.graph,
            node,
            dependencies,
            output,
            Some(PreparedKeyedContext {
                family: Some(self.family().clone()),
                key: Some(self.key().clone()),
                ..PreparedKeyedContext::default()
            }),
            &mut TierPolicyResolver::new(
                runtime.config.node_meta(),
                runtime.config.tier_policies(),
                runtime.config.fallback_comparator(),
            ),
        )?;
        Ok(node)
    }
}

impl crate::data::graph::SignalGraph {
    /// Create a process-local projection graph using the operational policy.
    pub fn for_observed_projections() -> Self {
        let mut graph = Self::new();
        graph
            .try_set_runtime_policy(crate::runtime_policy::SignalRuntimePolicy::operational())
            .expect("the operational Signal preset is valid");
        graph
    }

    /// Retain the recipe identity with the observed output of a process-local
    /// projection. The original graph owns both its node and its keyed receipt.
    pub fn publish_observed_keyed_projection(
        &mut self,
        node: NodeId,
        recipe: crate::data::output::KeyedComputation,
        dependencies: impl IntoIterator<Item = DependencyEdge>,
        output: impl crate::data::output::IntoNodeEvaluationResult,
    ) -> Result<(), SignalError> {
        apply_observed_output(
            self,
            node,
            dependencies,
            output,
            Some(PreparedKeyedContext {
                family: Some(recipe.family),
                key: Some(recipe.key),
                memo_key: recipe.memo_key,
                ..PreparedKeyedContext::default()
            }),
            &mut crate::data::comparator::DefaultComparatorPolicyResolver::default(),
        )
    }

    /// Settle an already registered process-local projection from its admitted
    /// host output and exact read set.
    pub fn publish_observed_projection(
        &mut self,
        node: NodeId,
        dependencies: impl IntoIterator<Item = DependencyEdge>,
        output: impl crate::data::output::IntoNodeEvaluationResult,
    ) -> Result<(), SignalError> {
        apply_observed_output(
            self,
            node,
            dependencies,
            output,
            None,
            &mut crate::data::comparator::DefaultComparatorPolicyResolver::default(),
        )
    }
}

fn apply_observed_output(
    graph: &mut crate::data::graph::SignalGraph,
    node: NodeId,
    dependencies: impl IntoIterator<Item = DependencyEdge>,
    output: impl crate::data::output::IntoNodeEvaluationResult,
    keyed: Option<PreparedKeyedContext>,
    resolver: &mut impl crate::data::comparator::ComparatorPolicyResolver,
) -> Result<(), SignalError> {
    let dependencies = CanonicalDependencies::new(dependencies);
    let edits = graph.reconcile_dependencies(node, dependencies.as_slice())?;
    let mut prepared = PreparedEvaluation::from_result(output);
    if let Some(keyed) = keyed {
        prepared = prepared.with_keyed(keyed);
    }
    apply_prepared_evaluation_after_dependencies_with_policy(
        graph,
        node,
        prepared,
        resolver,
        None,
        edits.added.saturating_add(edits.removed),
        None,
        false,
        &mut EvaluationWork::Ordinary,
    )?;
    Ok(())
}
