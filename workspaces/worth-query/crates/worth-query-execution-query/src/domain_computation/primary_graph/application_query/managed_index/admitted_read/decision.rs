//! A decision's declared Parent, its read basis, and the Source it records.
pub mod fold;
use worth_relational::facade::{identity::EntityId, runtime::ManagedIndexSourceChanges};

#[derive(Clone, Copy)]
pub(crate) struct DecisionEntityRoot {
    pub index: &'static str,
    pub entity: &'static str,
    pub source_delta: bool,
}

/// The projection values and, for an entity probe, their exact disclosed roots.
pub(crate) enum DecisionRows<T> {
    Values(Vec<T>),
    Entities { rows: Vec<(EntityId, T)>, previous_output: bool },
    SourceDelta(Arc<ManagedIndexSourceChanges>),
}

impl<T> DecisionRows<T> {
    pub(in super::super) fn new(
        values: Vec<T>,
        roots: impl ExactSizeIterator<Item = EntityId>,
        entities: bool,
        execution: &ExecutionRequest<'_, '_>,
        allocation: &SourceFactsAllocation,
    ) -> Result<Self, Denial> {
        if !entities {
            return Ok(Self::Values(values));
        }
        if roots.len() != values.len() {
            return Err(Denial::ForeignAssociation);
        }
        let count = roots.len();
        allocation.claim_slice::<(EntityId, T)>(execution, count)?;
        SourceFactsAllocation::work(execution, count as u64)?;
        let mut rows: Vec<_> = roots.zip(values).collect();
        // Custom Parent ordering may differ from canonical entity order.
        if !rows.is_sorted_by_key(|(entity, _)| *entity) {
            SourceFactsAllocation::work(
                execution,
                (count as u64).saturating_mul(u64::from(count.ilog2() + 1)),
            )?;
            rows.sort_unstable_by_key(|(entity, _)| *entity);
        }
        Ok(Self::Entities { rows, previous_output: false })
    }
}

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
    PreviousOutput,
    Applied(super::super::AppliedManagedIndexRead<'read>),
}

pub(crate) fn read_decision<S, B>(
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
    entity_root: Option<DecisionEntityRoot>,
) -> Result<
    (DecisionRows<ResultValue<S, B>>, DecisionSource),
    super::super::WorthQueryManagedIndexDenial,
>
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
    let source_delta = entity_root.is_some_and(|root| root.source_delta);
    if source_delta
        && (applied.is_none()
            || access.producer_index_basis::<B>() != Some(super::super::ProducerIndexBasis::AuthoredSource))
    {
        return Err(super::super::denial::managed_index_denial(
            super::super::denial::ReceiverCause::Provider(Denial::ForeignAssociation),
            None,
        ));
    }
    with_decision_parent::<S, B, _>(
        execution,
        access,
        intent,
        context,
        admit_scope,
        native,
        applied,
        |plan, association, basis, native, allocation| {
            if let Some(DecisionEntityRoot { index, entity, .. }) = entity_root {
                let definition = association.definition().parts();
                if definition.name != index
                    || definition.entity != entity
                    || plan.query.read_graph().root_entity() != entity
                {
                    return Err(Denial::ForeignAssociation);
                }
            }
            let basis = match basis {
                DecisionBasis::Applied(applied) => {
                    return super::super::applied_read::read_decision::<S, B>(
                        execution,
                        access,
                        plan,
                        applied,
                        association,
                        allocation,
                        native,
                        entity_root,
                    )
                }
                basis => basis,
            };
            let completed = read::<S, B>(execution, access, plan, association, native, allocation)?;
            let dependency = completed
                .read
                .result_set_observation()
                .source()
                .invocation_managed_source()
                .map_err(|_| Denial::ForeignAssociation)?
                .ok_or(Denial::ForeignAssociation)?;
            let previous_output = matches!(&basis, DecisionBasis::PreviousOutput);
            let dependency = committed_source(execution, allocation, dependency, basis)?;
            if source_delta {
                allocation.claim_arc::<ManagedIndexSourceChanges>(execution)?;
                return Ok((DecisionRows::SourceDelta(Arc::default()), dependency));
            }
            let (values, sources, _, _) = completed.read.into_whole_result_parts();
            let mut rows = DecisionRows::new(
                values,
                sources.iter().map(|source| source.source_root()),
                entity_root.is_some(),
                execution,
                allocation,
            )?;
            if let DecisionRows::Entities { previous_output: historical, .. } = &mut rows {
                *historical = previous_output;
            }
            Ok((rows, dependency))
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
    use super::super::ProducerIndexBasis;
    let declared = access.producer_index_basis::<B>();
    let previous_output = match declared {
        Some(ProducerIndexBasis::PriorCommittedOutput) => true,
        Some(ProducerIndexBasis::SettledParent)
            if access
                .applied_participants
                .is_some_and(|assembly| assembly.has_settled_parent_basis()) =>
        {
            true
        }
        Some(ProducerIndexBasis::SettledParent) => {
            return Err(managed_index_denial(
                ReceiverCause::Provider(Denial::ForeignAssociation),
                Some(allocation),
            ));
        }
        Some(ProducerIndexBasis::AuthoredSource) | None => false,
    };
    let consume = |plan: BoundPlan<'_, S, B>, native: &mut ApplicationQueryNativeAccess<'_>| {
        // The resolved scope and principal are admitted by the operation's
        // declared authority before any Parent or provider work.
        if !admit_scope(plan.scope.entity_id(), plan.graph_work.principal()) {
            return Err(Denial::ForeignAssociation);
        }
        let association = admit_parent::<S, B>(execution, access, &plan, native, &allocation)?;
        let basis = if previous_output {
            DecisionBasis::PreviousOutput
        } else {
            decision_basis::<S, B>(execution, access, &plan, &association, applied, &allocation)?
        };
        consume(plan, association, basis, native, &allocation)
    };
    let result = match applied.filter(|_| !previous_output) {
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
    basis: DecisionBasis<'_>,
) -> Result<DecisionSource, Denial> {
    Ok(DecisionSource::Committed(match basis {
        DecisionBasis::Committed(Some(alignment)) => {
            allocation.claim_arc::<ManagedSourceRead>(execution)?;
            Arc::new(source.as_ref().clone().with_applied_alignment(alignment))
        }
        DecisionBasis::PreviousOutput => {
            allocation.claim_arc::<ManagedSourceRead>(execution)?;
            Arc::new(source.as_ref().clone().for_previous_output())
        }
        DecisionBasis::Committed(None) => Arc::clone(source),
        DecisionBasis::Applied(_) => return Err(Denial::ForeignAssociation),
    }))
}
