//! A decision folds the Source its declared Parent already lets it read.
use super::super::super::{
    index_fold::{AdmittedOrderedIndexFold, IndexRows, WorthQueryManagedIndexFold},
    maintained_read,
};
use super::*;

/// Folds the Parent scope's Source on the decision's committed basis. The
/// returned dependency is the whole Source, because a fold reads every row.
pub fn fold_decision<S, B, I>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    intent: B::Input,
    context: &std::cell::Cell<
        crate::domain_computation::primary_graph::handler::DecisionContextUse,
    >,
    admit_scope: &mut dyn FnMut(
        worth_relational::facade::identity::EntityId,
        worth_relational::facade::identity::EntityId,
    ) -> bool,
    native: &mut ApplicationQueryNativeAccess<'_>,
    applied: Option<super::super::super::AppliedManagedIndexRead<'_>>,
    rows: &IndexRows<'_, S, I>,
) -> Result<
    (AdmittedOrderedIndexFold<I::Summary>, DecisionSource),
    super::super::super::WorthQueryManagedIndexDenial,
>
where
    S: ApplicationSchema + 'static,
    B: ApplicationQueryBinding<S>,
    B::Input:
        worth_query_declaration::facade::application_query::ApplicationQueryIntent<S, Binding = B>,
    B::ScopeBinding:
        worth_query_declaration::facade::application_query::ApplicationQueryScopeResolution<
            S,
            B::PrincipalIdentity,
        >,
    I: WorthQueryManagedIndexFold<S>,
    ResultValue<S, B>: WorthQueryApplicationProjection<S, B::Query>,
{
    with_decision_parent::<S, B, _>(
        execution,
        access,
        intent,
        context,
        admit_scope,
        native,
        applied,
        |plan, association, basis, native, allocation| {
            let alignment = match basis {
                DecisionBasis::Committed(alignment) => alignment,
                // An unaligned candidate retains no maintained root to fold.
                DecisionBasis::Applied(_) => {
                    return Err(Denial::NativeSource(
                        worth_relational::facade::runtime::ManagedIndexSourcePreparationDenial::RootUnavailable,
                    ));
                }
            };
            let adapter = access
                .application
                .managed_indexes
                .get_admitted::<I>(execution, allocation)?
                .filter(|adapter| adapter.installed().admits_association(&association))
                .ok_or(Denial::ForeignAssociation)?;
            let selector =
                retain_scope(execution, plan.scope, plan.query.name()).map_err(|cause| {
                    SourceQueryObservationStop::Read(
                        super::super::super::super::WorthQueryAdmittedOneShotStop::Execution(cause),
                    )
                })?;
            let folded = maintained_read::fold::fold::<S, I>(
                execution,
                access.application,
                access,
                &plan.graph_work,
                plan.controls.request_scope(),
                &association,
                &selector,
                &adapter,
                &plan.parameters,
                rows,
                allocation,
                native,
            )?;
            Ok((
                folded.fold,
                committed_source(execution, allocation, &folded.source, alignment)?,
            ))
        },
    )
}
