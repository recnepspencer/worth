//! Ordinary declared index queries inside an admitted decision reader.

use super::*;
use crate::domain_computation::primary_graph::application_query::{
    self, ApplicationQueryNativeAccess, SourceQueryReaderAccess,
};
use crate::domain_computation::primary_graph::application_query::managed_index::index_fold::{
    AdmittedOrderedIndexFold, IndexRows, WorthQueryManagedIndexFold,
};
use worth_query_execution_lineage::facade::handler_outcome::HandlerExecutionDenial;
use worth_query_declaration::facade::{
    application_query::{
        ApplicationManagedIndexBinding, ApplicationManagedIndexQueryIntent, ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::{ApplicationEntityMarkerIdentity, ApplicationStructuredValueBinding},
};
use worth_relational::facade::identity::EntityId;
use worth_query_execution_lineage::facade::ports::InvariantProjectionReaderInternalPort as _;
use worth_query_execution_lineage::facade::ports::OperationInvariantProjectionReaderInternalPort as _;
use worth_query_execution_lineage::facade::primary_graph::invariant_projection::operation_reader::managed_index::{
    IndexDecisionFailure as Failure, WorthQueryComputationManagedIndexDenial,
};

type Summary<S, Intent> =
    <<Intent as ApplicationManagedIndexQueryIntent<S>>::Index as WorthQueryManagedIndexFold<S>>::Summary;
type Value<S, B> =
    <<B as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;

use application_query::managed_index::{DecisionEntityRoot, DecisionRows};
use std::sync::Arc;

type Index<S, B> =
    <<B as ApplicationQueryBinding<S>>::Input as ApplicationManagedIndexQueryIntent<S>>::Index;
pub(crate) type IndexEntity<S, B> = WorthQueryInvariantEntityIdentity<
    S, <Index<S, B> as ApplicationManagedIndexBinding<S>>::Entity,
>;
type EntityHit<S, B> = (IndexEntity<S, B>, Value<S, B>);

mod basis;
mod scope_authority;
mod source_delta;
pub(crate) use source_delta::observed_source_delta;

const fn unavailable() -> Failure {
    Failure::ContextUnavailable
}

/// The handler's door: each refusal keeps the exact boxed cause it had.
pub fn index_query<Schema: ApplicationSchema, Operation, B>(
    reader_self: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        '_,
        '_,
        Schema,
        Operation,
    >,
    source_query: Option<&SourceQueryReaderAccess<'_, Schema>>,
    intent: B::Input,
) -> Result<Vec<Value<Schema, B>>, HandlerExecutionDenial>
where
    B: ApplicationQueryBinding<Schema>,
    B::Input: ApplicationQueryIntent<Schema, Binding = B>,
    B::ScopeBinding: ApplicationQueryScopeResolution<Schema, B::PrincipalIdentity>,
    Value<Schema, B>: application_query::WorthQueryApplicationProjection<Schema, B::Query>,
{
    decision_index_read::<Schema, Operation, B, _>(
        reader_self,
        source_query,
        |execution, access, context, admit_scope, native, applied| {
            application_query::managed_index::read_decision::<Schema, B>(
                execution,
                access,
                intent,
                context,
                admit_scope,
                native,
                applied,
                None,
            )
        },
    )
    .and_then(values_only)
    .map_err(Failure::into_handler)
}

/// A partitioned computation's owner call makes the same issued decision
/// read. The read's facts are recorded with that call, and its refusal is
/// retained as a typed, comparable computation read denial.
pub(in crate::domain_computation::primary_graph) fn computation_index_query<
    Schema: ApplicationSchema,
    Operation,
    B,
>(
    reader_self: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        '_,
        '_,
        Schema,
        Operation,
    >,
    source_query: Option<&SourceQueryReaderAccess<'_, Schema>>,
    intent: B::Input,
) -> Result<Vec<Value<Schema, B>>, WorthQueryComputationManagedIndexDenial>
where
    B: ApplicationQueryBinding<Schema>,
    B::Input: ApplicationQueryIntent<Schema, Binding = B>,
    B::ScopeBinding: ApplicationQueryScopeResolution<Schema, B::PrincipalIdentity>,
    Value<Schema, B>: application_query::WorthQueryApplicationProjection<Schema, B::Query>,
{
    if let Some(context) = reader_self.source_context_use() {
        context.set(context.get().source_query_permission());
    }
    decision_index_read::<Schema, Operation, B, _>(
        reader_self,
        source_query,
        |execution, access, context, admit_scope, native, applied| {
            application_query::managed_index::read_decision::<Schema, B>(
                execution,
                access,
                intent,
                context,
                admit_scope,
                native,
                applied,
                None,
            )
        },
    )
    .and_then(values_only)
    .map_err(Failure::into_computation)
}

fn values_only<T>(rows: DecisionRows<T>) -> Result<Vec<T>, Failure> {
    match rows {
        DecisionRows::Values(values) => Ok(values),
        DecisionRows::Entities { .. } | DecisionRows::SourceDelta(_) => Err(Failure::ForeignProjection),
    }
}

pub(in crate::domain_computation::primary_graph) fn index_query_entities<S, Operation, B>(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, S, Operation>,
    source_query: Option<&SourceQueryReaderAccess<'_, S>>,
    intent: B::Input,
) -> Result<Vec<EntityHit<S, B>>, HandlerExecutionDenial>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
    B::Input: ApplicationManagedIndexQueryIntent<S, Binding = B>,
    B::ScopeBinding: ApplicationQueryScopeResolution<S, B::PrincipalIdentity>,
    Value<S, B>: application_query::WorthQueryApplicationProjection<S, B::Query>,
{
    let entity = <Index<S, B> as ApplicationManagedIndexBinding<S>>::Entity::IDENTIFIER;
    let index = <Index<S, B> as ApplicationManagedIndexBinding<S>>::NAME;
    let read = decision_index_read::<S, Operation, B, _>(
        reader,
        source_query,
        |execution, access, context, admit_scope, native, applied| {
            application_query::managed_index::read_decision::<S, B>(
                execution,
                access,
                intent,
                context,
                admit_scope,
                native,
                applied,
                Some(DecisionEntityRoot { index, entity, source_delta: false }),
            )
        },
    );
    let result = (|| {
        let DecisionRows::Entities { rows, previous_output } = read? else {
            return Err(Failure::ForeignProjection);
        };
        let mut native = reader.reader_mut().native_read();
        let kind = native
            .layout
            .entity_kind(entity)
            .ok_or(Failure::ForeignProjection)?;
        let entity: Arc<str> = Arc::from(entity);
        Ok(rows
            .into_iter()
            .map(|(id, value)| (native.managed_index_entity(id, &entity, kind, previous_output), value))
            .collect())
    })();
    if result.is_err() {
        reader.decision_facts_mut().fail_managed_source();
    }
    result.map_err(Failure::into_handler)
}

/// The handler's fold door: the same declared Parent authority as a probe,
/// and the whole Source recorded as what the decision depends on.
pub fn index_fold<Schema: ApplicationSchema, Operation, Intent>(
    reader_self: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        '_,
        '_,
        Schema,
        Operation,
    >,
    source_query: Option<&SourceQueryReaderAccess<'_, Schema>>,
    parent: Intent,
    rows: &IndexRows<'_, Schema, Intent::Index>,
) -> Result<AdmittedOrderedIndexFold<Summary<Schema, Intent>>, HandlerExecutionDenial>
where
    Intent: ApplicationManagedIndexQueryIntent<Schema>,
    Intent::Index: WorthQueryManagedIndexFold<Schema>,
    <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            Schema,
            <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
    Value<Schema, Intent::Binding>: application_query::WorthQueryApplicationProjection<
        Schema,
        <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
    >,
{
    decision_index_read::<Schema, Operation, Intent::Binding, _>(
        reader_self,
        source_query,
        |execution, access, context, admit_scope, native, applied| {
            application_query::managed_index::fold_decision::<
                Schema,
                Intent::Binding,
                Intent::Index,
            >(
                execution, access, parent, context, admit_scope, native, applied, rows,
            )
        },
    )
    .map_err(Failure::into_handler)
}

/// The issued decision read: declared Parent and projected fields first, then
/// the read basis (the committed admitted basis, or an applied candidate's
/// issuing assembly), then the resolved scope's declared authority, all
/// before any provider call. The complete managed Source fact of every read,
/// per scope, is recorded with the owning decision or computation call.
fn decision_index_read<Schema: ApplicationSchema, Operation, B, R>(
    reader_self: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        '_,
        '_,
        Schema,
        Operation,
    >,
    source_query: Option<&SourceQueryReaderAccess<'_, Schema>>,
    read: impl FnOnce(
        &worth_execution::ExecutionRequest<'_, '_>,
        &SourceQueryReaderAccess<'_, Schema>,
        &std::cell::Cell<crate::domain_computation::primary_graph::handler::DecisionContextUse>,
        &mut dyn FnMut(EntityId, EntityId) -> bool,
        &mut ApplicationQueryNativeAccess<'_>,
        Option<application_query::managed_index::AppliedManagedIndexRead<'_>>,
    ) -> Result<
        (R, application_query::managed_index::DecisionSource),
        application_query::managed_index::WorthQueryManagedIndexDenial,
    >,
) -> Result<R, Failure>
where
    B: ApplicationQueryBinding<Schema>,
{
    let result = (|| {
        let access = source_query.ok_or_else(unavailable)?;
        let context = reader_self.source_context_use().ok_or_else(unavailable)?;
        let admission = reader_self.admission_identity().ok_or_else(unavailable)?;
        let contracts = reader_self
            .admitted_contracts()
            .cloned()
            .ok_or_else(unavailable)?;
        use application_query::managed_index::ProducerIndexBasis;
        let historical = matches!(
            access.producer_index_basis::<B>(),
            Some(ProducerIndexBasis::PriorCommittedOutput | ProducerIndexBasis::SettledParent)
        );
        let authority = scope_authority::DeclaredScopeAuthority::admit::<Schema, Operation, B>(
            reader_self,
            &contracts,
            historical,
        )?;
        let installed = access
            .application
            .installed_schema()
            .installed_query_binding::<B>()
            .map_err(Failure::Installation)?;
        for field in installed.query().read_graph().projections() {
            let target = worth_query_installation::facade::ApplicationOperationDecisionReadTarget::Field {
                entity: field.entity().to_owned(),
                aspect: field.aspect().to_owned(),
                field: field.field().to_owned(),
            };
            if historical {
                // Home admitted these fields through this specific prior-basis Parent.
                // Keep the operation's field declaration check and the Parent's READ.
                use worth_query_execution_lineage::facade::primary_graph::invariant_projection::operation_reader::decision_plan::native_decision::admit_target;
                admit_target(Some(&contracts), &target)
            } else {
                reader_self.admit_decision_target(&target)
            }
            .map_err(Failure::Undeclared)?;
        }
        let basis = basis::DecisionReadBasis::admit(reader_self, access)?;
        let execution = reader_self.reader().execution();
        let mut native = basis.native_access(access)?;
        let (value, observation) = read(
            execution,
            access,
            context,
            &mut |scope, principal| authority.admit_scope(reader_self, scope, principal),
            &mut native,
            basis.applied(),
        )
        .map_err(|cause| match authority.take_stop() {
            Some(stop) => Failure::ScopeTraversal(stop),
            None => Failure::ManagedIndex(cause),
        })?;
        let snapshot = reader_self.reader().snapshot();
        let storage = reader_self.reader().retention_control();
        let facts = reader_self.decision_facts_mut();
        use application_query::managed_index::DecisionSource;
        match observation {
            DecisionSource::Committed(observation) => {
                facts.record_managed_source(&observation, admission, contracts, snapshot, execution)
            }
            DecisionSource::Applied {
                facts: observed,
                authorization,
                allocation: _allocation,
            } => facts.record_applied_managed_source(
                observed,
                &authorization,
                admission,
                contracts,
                snapshot,
                storage,
            ),
        }
        .map_err(Failure::Native)?;
        Ok(value)
    })();
    if result.is_err() {
        reader_self.decision_facts_mut().fail_managed_source();
    }
    result
}
