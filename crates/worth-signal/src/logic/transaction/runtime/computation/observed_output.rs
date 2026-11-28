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
        let dependencies = CanonicalDependencies::new(dependencies);
        let edits = runtime
            .graph
            .reconcile_dependencies(node, dependencies.as_slice())?;
        let prepared = PreparedEvaluation::from_result(output).with_keyed(PreparedKeyedContext {
            family: Some(self.family().clone()),
            key: Some(self.key().clone()),
            ..PreparedKeyedContext::default()
        });
        let mut resolver = TierPolicyResolver::new(
            runtime.config.node_meta(),
            runtime.config.tier_policies(),
            runtime.config.fallback_comparator(),
        );
        apply_prepared_evaluation_after_dependencies_with_policy(
            &mut runtime.graph,
            node,
            prepared,
            &mut resolver,
            None,
            edits.added.saturating_add(edits.removed),
            None,
            false,
            &mut EvaluationWork::Ordinary,
        )?;
        Ok(node)
    }
}
