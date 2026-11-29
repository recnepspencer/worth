//! Read a verified monoidal summary through the caller's original request.
use super::{node_backing::ProviderNodeBacking, TypedIndexProvider};
use super::super::{
    invocation::{controlled, provider_result}, WorthQueryManagedIndexProvider,
    WorthQueryManagedIndexStop as Stop, WorthQueryManagedIndexWorkDenial as Denial,
};
use std::any::Any;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use worth_relational::facade::runtime::CustomInvariantReadBudget;

pub(super) fn read<S, I, P>(
    adapter: &TypedIndexProvider<S, I, P>,
    execution: &ExecutionRequest<'_, '_>,
    payload: &(dyn Any + Send + Sync),
    budget: Option<&CustomInvariantReadBudget<'_>>,
    output: &mut dyn Any,
) -> Result<(), Denial>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    use worth_query_declaration::facade::application_query::ApplicationManagedIndexMembership;
    controlled(execution, |control| {
        let source_control = budget.map(|budget| control.under_source(budget));
        let control = source_control.as_ref().unwrap_or(control);
        control.checkpoint(1)?;
        if I::MEMBERSHIP != ApplicationManagedIndexMembership::CheckedSummarySourceTree {
            return Err(control.refuse(Stop::SummaryUnavailable).into());
        }
        let output = output.downcast_mut::<Option<P::Summary>>()
            .ok_or_else(|| control.refuse(Stop::SummaryUnavailable))?;
        let backing = payload.downcast_ref::<ProviderNodeBacking<S, I, P>>()
            .filter(|backing| backing.structure.is_some())
            .ok_or_else(|| control.refuse(Stop::SourceStructureUnavailable))?;
        let identity = adapter.provider.fold_identity()
            .ok_or_else(|| control.refuse(Stop::SummaryUnavailable))?;
        let summary = match backing.nodes.root() {
            None => identity,
            Some(root) => {
                let node = backing.nodes.get(root, control)?;
                provider_result(execution, control, adapter.provider.node_summary(node, control))?.clone()
            }
        };
        *output = Some(summary);
        Ok(())
    })
}
