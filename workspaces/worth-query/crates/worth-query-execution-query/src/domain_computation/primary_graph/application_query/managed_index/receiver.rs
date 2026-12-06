//! Binding-aware one-shot entry; ordinary queries keep their existing engine.
use super::{
    denial::{
        ReceiverCause, WorthQueryManagedIndexDenial as Denial,
        WorthQueryManagedIndexRefusal as Refusal,
    },
    execution::ProviderExecutionDenial,
};
use std::sync::Arc;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_query::{ApplicationQueryBinding, ApplicationQueryScopeBinding},
    application_schema::{ApplicationSchema, ApplicationStructuredValueBinding},
};
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;
use {
    crate::domain_computation::primary_graph::{
        application_query::{
            authorized_read::{
                execute_authorized_read_with_access, WorthQueryAuthorizedApplicationReadDenial,
            },
            one_shot,
            read_execution::{self, read_plan::ReadPlan, ReadInterruption},
            WorthQueryAdmittedApplicationQueryPlan, WorthQueryApplicationOneShotResult,
            WorthQueryApplicationProjection,
        },
        source_facts::SourceFactsAllocation,
        WorthQueryPrimaryGraphApplicationRuntime,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

mod context;
mod eviction;
mod fold;
mod lifecycle;
pub mod watch;
pub use watch::{
    WorthQueryManagedIndexWatch, WorthQueryManagedIndexWatchOutcome,
    WorthQueryManagedIndexWatchUpdate,
};

pub type ResultValue<S, B> =
    <<B as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
pub type BoundPlan<'a, S, B> = WorthQueryAdmittedApplicationQueryPlan<
    'a, S, <B as ApplicationQueryBinding<S>>::Query,
    <<B as ApplicationQueryBinding<S>>::ParameterBinding as ApplicationStructuredValueBinding>::Value,
    ResultValue<S, B>, <B as ApplicationQueryBinding<S>>::Principal,
    <B as ApplicationQueryBinding<S>>::PrincipalIdentity,
    <<B as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope,
>;
enum ManagedParentCapture {
    None,
    Watch,
}
struct ManagedParentRead<'plan, S: ApplicationSchema, B: ApplicationQueryBinding<S>> {
    plan: BoundPlan<'plan, S, B>,
    observation: ManagedParentObservation,
}
struct ManagedParentObservation {
    kernel: read_execution::RawNonLiveKernelOutcome,
    authorization: super::super::WorthQueryApplicationAuthorizationWorkEvidence,
    proof: crate::domain_computation::provider_session::WorthQuerySessionGraphReadProof,
    selection: Option<super::selection::MaintainedWatchSelection>,
}

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    /// Executes this actual typed binding. A committed managed selector uses
    /// its existing Ready registration; Created/Evicted requires explicit rebuild.
    pub fn execute_application_query_binding_one_shot<B>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        plan: BoundPlan<'_, S, B>,
    ) -> Result<WorthQueryApplicationOneShotResult<B::Query, ResultValue<S, B>>, Denial>
    where
        B: ApplicationQueryBinding<S>,
        ResultValue<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        let execution = execution_request_for(phase, &self.product_runtime)
            .map_err(|_| crate::domain_computation::primary_graph::application_query::managed_index::denial::managed_index_denial(ReceiverCause::Refused(Refusal::ForeignPhase), None))?;
        if !std::ptr::eq(binding.query(), plan.query) {
            return Err(crate::domain_computation::primary_graph::application_query::managed_index::denial::managed_index_denial(
                ReceiverCause::Refused(Refusal::ForeignBinding),
                None,
            ));
        }
        if plan.query.read_graph().managed_index_selection().is_none() {
            return self
                .execute_application_query_one_shot_with_request(&execution, plan)
                .map_err(|cause| crate::domain_computation::primary_graph::application_query::managed_index::denial::managed_index_denial(ReceiverCause::Read(cause), None));
        }
        let allocation = SourceFactsAllocation::open(&execution)
            .map_err(|cause| crate::domain_computation::primary_graph::application_query::managed_index::denial::managed_index_denial(ReceiverCause::Execution(cause), None))?;
        self.execute_managed_parent(&execution, binding, external, plan, &allocation)
            .map_err(|cause| crate::domain_computation::primary_graph::application_query::managed_index::denial::managed_index_denial(cause, Some(allocation)))
    }

    fn execute_managed_parent<B>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        mut plan: BoundPlan<'_, S, B>,
        allocation: &Arc<SourceFactsAllocation>,
    ) -> Result<WorthQueryApplicationOneShotResult<B::Query, ResultValue<S, B>>, ReceiverCause>
    where
        B: ApplicationQueryBinding<S>,
        ResultValue<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        let observation = context::with_maintained_read(
            execution,
            self,
            binding,
            &mut plan,
            allocation,
            |plan, context| {
                self.observe_managed_parent::<B>(
                    execution,
                    plan,
                    context,
                    external,
                    allocation,
                    ManagedParentCapture::None,
                )
            },
        )?;
        self.finish_managed_parent::<B>(
            execution,
            ManagedParentRead { plan, observation },
            watch::ManagedParentCompletionCapture::None,
        )
        .map(|completed| completed.read)
    }

    fn finish_managed_parent<B>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        read: ManagedParentRead<'_, S, B>,
        capture: watch::ManagedParentCompletionCapture,
    ) -> Result<
        one_shot::outcome::CompletedOneShotRead<
            B::Query,
            ResultValue<S, B>,
            watch::ManagedParentCompletionCapture,
        >,
        ReceiverCause,
    >
    where
        B: ApplicationQueryBinding<S>,
        ResultValue<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        let decode = crate::domain_computation::primary_graph::value_decode::ValueDecodeState::new(
            self.installed_schema().value_bindings().clone(),
        );
        one_shot::outcome::complete_one_shot_with_capture(
            execution,
            self,
            &decode,
            read.plan,
            read.observation.kernel,
            read.observation.authorization,
            read.observation.proof,
            |kernel, governance, request, query| {
                read_execution::project_non_live_kernel_with_decode::<
                    S,
                    B::Query,
                    ResultValue<S, B>,
                    _,
                >(
                    execution,
                    &decode,
                    kernel,
                    governance,
                    || one_shot::plan_admission::admit_request(request, query),
                    |projection| {
                        one_shot::denial(
                            super::super::WorthQueryApplicationOneShotDenialKind::Projection(
                                projection.kind(),
                            ),
                            query,
                            projection.subject(),
                        )
                    },
                )
            },
            |_, _| Ok(capture),
        )
    }

    fn read_managed_parent<'plan, B>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        plan: BoundPlan<'plan, S, B>,
        context: context::ParentContext<'_, S>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        allocation: &Arc<SourceFactsAllocation>,
        capture: ManagedParentCapture,
    ) -> Result<ManagedParentRead<'plan, S, B>, ReceiverCause>
    where
        B: ApplicationQueryBinding<S>,
        ResultValue<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        let observation = self.observe_managed_parent::<B>(
            execution, &plan, context, external, allocation, capture,
        )?;
        Ok(ManagedParentRead { plan, observation })
    }

    fn observe_managed_parent<B>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        plan: &BoundPlan<'_, S, B>,
        context: context::ParentContext<'_, S>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        allocation: &Arc<SourceFactsAllocation>,
        capture: ManagedParentCapture,
    ) -> Result<ManagedParentObservation, ReceiverCause>
    where
        B: ApplicationQueryBinding<S>,
        ResultValue<S, B>: WorthQueryApplicationProjection<S, B::Query>,
    {
        let adapter = self
            .managed_indexes
            .executor(execution, &context.association, allocation)?
            .ok_or(ReceiverCause::Refused(Refusal::MissingProvider))?;
        let parameter = &context
            .association
            .access_contract()
            .meaning()
            .parent_graph()
            .managed_index_selection()
            .ok_or(ReceiverCause::Refused(Refusal::NotIndexParent))?
            .parts()
            .probe_parameter;
        let storage = one_shot::outcome::material::MaterialCompletion::new(execution, allocation);
        let count = plan.parameters.bindings().len().checked_add(1)
            .and_then(|n| n.checked_mul(parameter.len().checked_add(1)?))
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(worth_relational::facade::transactions::RelationalExecutionDenialCause::WorkCounterOverflow)?;
        storage.work(count)?;
        let probe = plan
            .parameters
            .bindings()
            .iter()
            .find(|(name, _)| name.as_ref() == parameter.as_str())
            .map(|(_, value)| value)
            .ok_or(ReceiverCause::Refused(Refusal::MissingProbe))?;
        let lease = if let Some(head_security) = context.maintained_read_security() {
            let shared = context
                .selected
                .retain_selection(execution)?
                .prepare_shared_query_basis()
                .map_err(|(_, cause)| {
                    ReceiverCause::Provider(ProviderExecutionDenial::NativeAdmission(cause))
                })?;
            let access = crate::domain_computation::primary_graph::application_query::output_source_observation::SourceQueryReaderAccess::ordinary(
                self,
                &shared,
                external,
                plan.controls.request_scope(),
            )
            .with_head_security(Some(head_security));
            adapter
                .select_admitted(
                    execution,
                    self,
                    &access,
                    &plan.graph_work,
                    plan.controls.request_scope(),
                    &context.association,
                    &context.selector,
                    probe,
                    &plan.parameters,
                    &plan.governance,
                    allocation,
                    context.audience.as_ref(),
                    &mut crate::domain_computation::primary_graph::application_query::ApplicationQueryNativeAccess::acquire(),
                )
                .map_err(ReceiverCause::Provider)?
        } else {
            adapter
                .select(
                    execution,
                    self,
                    &plan.graph_work,
                    plan.controls.request_scope(),
                    &context.association,
                    &context.selected,
                    external,
                    &context.selector,
                    probe,
                    &plan.parameters,
                    &plan.governance,
                    allocation,
                )
                .map_err(ReceiverCause::Provider)?
        };
        let rows = lease
            .rows(&plan.graph_work, plan.controls.request_scope())
            .map_err(|cause| ReceiverCause::Provider(ProviderExecutionDenial::Selection(cause)))?;
        let (kernel, authorization, proof) =
            execute_authorized_read_with_access(execution, self, plan, |runtime, graph, security, plan| {
                let audience = context.audience.as_ref();
                if audience.is_some_and(|audience| !audience.matches_security(security)) {
                    return Err(WorthQueryAuthorizedApplicationReadDenial::Authorization(
                        worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial::new(
                            worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(
                                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind::StaleAuthorization,
                            ),
                            plan.query.name(),
                        ),
                    ));
                }
                let mut read = ReadPlan::of(plan).with_row_audience(audience);
                read.managed_rows = Some(rows);
                read.material_source = Some(allocation);
                let mut raw = read_execution::read_bounded_plan_rows(
                    runtime,
                    execution,
                    graph,
                    &read,
                    None,
                    ReadInterruption::Query(plan.controls.request_scope()),
                    None,
                ).map_err(WorthQueryAuthorizedApplicationReadDenial::Read)?;
                if ResultValue::<S, B>::NAME_REQUIREMENT.reads_names() {
                    read_execution::persistent_names::observe_persistent_names(
                        runtime,
                        execution,
                        plan,
                        &mut raw,
                        ResultValue::<S, B>::NAME_REQUIREMENT.reads_groups(),
                    );
                }
                Ok(raw)
            })
            .map_err(|cause| {
                ReceiverCause::Read(one_shot::map_authorized_read_denial(
                    cause,
                    plan.query.name(),
                ))
            })?;
        lease
            .rows(&plan.graph_work, plan.controls.request_scope())
            .map_err(|cause| ReceiverCause::Provider(ProviderExecutionDenial::Selection(cause)))?;
        let selection = match capture {
            ManagedParentCapture::None => None,
            ManagedParentCapture::Watch => Some(
                lease
                    .capture_watch(&plan.graph_work, plan.controls.request_scope())
                    .map_err(|cause| {
                        ReceiverCause::Provider(ProviderExecutionDenial::Selection(cause))
                    })?,
            ),
        };
        // The genuine SDK request/session loan never enters the Sync read plan
        // and ends before the Parent's consuming Query terminal.
        drop(lease);
        Ok(ManagedParentObservation {
            kernel,
            authorization,
            proof,
            selection,
        })
    }
}
