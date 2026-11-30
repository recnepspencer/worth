//! A decision's declared Parent, its read basis, and the Source it records.
pub mod fold;
use super::*;
use crate::domain_computation::primary_graph::application_attempt::{
    AppliedSourceAlignment, ManagedSourceRead,
};

pub enum DecisionSource {
    Committed(Arc<ManagedSourceRead>),
    Applied {
        facts: Vec<crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationObservedFact>,
        authorization: Arc<crate::domain_computation::primary_graph::application_attempt::SourceReadAuthorization>,
        allocation: Arc<SourceFactsAllocation>,
    },
}

/// Where an admitted decision's index read takes its Source from.
enum DecisionBasis<'read> {
    /// The committed probe, with the read's candidate support when aligned.
    Committed(Option<Arc<AppliedSourceAlignment>>),
    Applied(super::super::AppliedManagedIndexRead<'read>),
}

pub fn read_decision<S, B>(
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
    applied: Option<super::super::AppliedManagedIndexRead<'_>>,
) -> Result<(Vec<ResultValue<S, B>>, DecisionSource), super::super::WorthQueryManagedIndexDenial>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
    B::Input:
        worth_query_declaration::facade::application_query::ApplicationQueryIntent<S, Binding = B>,
    B::ScopeBinding:
        worth_query_declaration::facade::application_query::ApplicationQueryScopeResolution<
            S,
            B::PrincipalIdentity,
        >,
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
                DecisionBasis::Applied(applied) => {
                    return super::super::applied_read::read_decision::<S, B>(
                        execution,
                        access,
                        plan,
                        applied,
                        association,
                        allocation,
                        native,
                    )
                }
            };
            let completed = read::<S, B>(execution, access, plan, association, native, allocation)?;
            let dependency = completed
                .read
                .result_set_observation()
                .source()
                .invocation_managed_source()
                .map_err(|_| Denial::ForeignAssociation)?
                .ok_or(Denial::ForeignAssociation)?;
            let dependency = committed_source(execution, allocation, dependency, alignment)?;
            Ok((completed.read.into_rows(), dependency))
        },
    )
}

/// Admits the decision's scope, its Parent and its read basis, then lends
/// them to `consume` before any provider work.
#[allow(clippy::too_many_arguments)]
fn with_decision_parent<S, B, R>(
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
    applied: Option<super::super::AppliedManagedIndexRead<'_>>,
    consume: impl FnOnce(
        BoundPlan<'_, S, B>,
        worth_query_installation::facade::WorthQueryInstalledManagedIndexParent,
        DecisionBasis<'_>,
        &mut ApplicationQueryNativeAccess<'_>,
        &Arc<SourceFactsAllocation>,
    ) -> Result<R, Denial>,
) -> Result<R, super::super::WorthQueryManagedIndexDenial>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
    B::Input:
        worth_query_declaration::facade::application_query::ApplicationQueryIntent<S, Binding = B>,
    B::ScopeBinding:
        worth_query_declaration::facade::application_query::ApplicationQueryScopeResolution<
            S,
            B::PrincipalIdentity,
        >,
    ResultValue<S, B>: WorthQueryApplicationProjection<S, B::Query>,
{
    use super::super::denial::{managed_index_denial, ReceiverCause};
    let allocation = SourceFactsAllocation::open(execution)
        .map_err(|cause| managed_index_denial(ReceiverCause::Execution(cause), None))?;
    let consume = |plan: BoundPlan<'_, S, B>, native: &mut ApplicationQueryNativeAccess<'_>| {
        // The resolved scope and principal are admitted by the operation's
        // declared authority before any Parent or provider work.
        if !admit_scope(plan.scope.entity_id(), plan.graph_work.principal()) {
            return Err(Denial::ForeignAssociation);
        }
        let association = admit_parent::<S, B>(execution, access, &plan, native, &allocation)?;
        let basis =
            decision_basis::<S, B>(execution, access, &plan, &association, applied, &allocation)?;
        consume(plan, association, basis, native, &allocation)
    };
    let result = match applied {
        Some(applied) => {
            context.set(context.get().source_query_permission());
            access.with_applied_plan::<B, _, Denial>(
                execution,
                intent,
                applied.before,
                applied.candidate,
                native,
                consume,
            )
        }
        None => access.with_plan::<B, _, Denial>(execution, intent, context, native, consume),
    };
    result.map_err(|cause| managed_index_denial(ReceiverCause::Provider(cause), Some(allocation)))
}

/// An aligned applied read keeps the committed index probe; its claim is the
/// read's candidate support. Anything else reads the candidate.
fn decision_basis<'read, S, B>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    plan: &BoundPlan<'_, S, B>,
    association: &worth_query_installation::facade::WorthQueryInstalledManagedIndexParent,
    applied: Option<super::super::AppliedManagedIndexRead<'read>>,
    allocation: &SourceFactsAllocation,
) -> Result<DecisionBasis<'read>, Denial>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
{
    let Some(applied) = applied else {
        let alignment = access
            .authored_prefix
            .then(|| {
                super::super::applied_alignment::authored_prefix::<S, B>(
                    execution,
                    access,
                    plan,
                    association,
                    allocation,
                )
            })
            .transpose()?;
        return Ok(DecisionBasis::Committed(alignment));
    };
    let alignment = applied.aligned(
        execution,
        access.application,
        association,
        plan.scope.entity_id(),
        plan.query.read_graph(),
        &worth_query_declaration::facade::application_query::ApplicationQueryBindingReference::of::<
            S,
            B,
        >(),
    )?;
    Ok(match alignment {
        Some(alignment) => DecisionBasis::Committed(Some(alignment)),
        None => DecisionBasis::Applied(applied),
    })
}

/// The committed observation a decision records, carrying its alignment.
fn committed_source(
    execution: &ExecutionRequest<'_, '_>,
    allocation: &Arc<SourceFactsAllocation>,
    source: &Arc<ManagedSourceRead>,
    alignment: Option<Arc<AppliedSourceAlignment>>,
) -> Result<DecisionSource, Denial> {
    Ok(DecisionSource::Committed(match alignment {
        Some(alignment) => {
            allocation.claim_arc::<ManagedSourceRead>(execution)?;
            Arc::new(source.as_ref().clone().with_applied_alignment(alignment))
        }
        None => Arc::clone(source),
    }))
}
