//! Fresh public Source READ precedes the existing managed-provider purpose.
mod checkpoint;
pub mod fold;
use super::{
    adapter::InstalledIndexProvider,
    execution::{purpose, ProviderExecutionDenial as Denial},
    selection::ManagedSelectionLease,
    source::{occurrences::PersistentSourceRows, service::ManagedSourceRoot},
    source_image::SourceBinding,
};
use crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryApplicationQueryGovernance;
use crate::domain_computation::primary_graph::application_query::row_audience::RowAudience;
use crate::domain_computation::primary_graph::SourceReadAuthorizationRuntimeExt;
use crate::domain_computation::{
    primary_graph::{
        application_attempt::ManagedSourceRead,
        application_query::{
            authorized_read::{
                execute_authorized_read, execute_selected_authorized_body_with_native_access,
            },
            one_shot::{
                map_authorized_read_denial, map_selected_read_stop, WorthQueryAdmittedOneShotStop,
                outcome::material::MaterialCompletion,
            },
            output_source_observation::{
                SourceQueryObservationStop, SourceQueryPreparationPhase, SourceQueryReaderAccess,
            },
            ApplicationQueryNativeAccess, WorthQueryApplicationQueryAdmissionDenial,
            WorthQueryObservedScopeSelector,
        },
        source_facts::SourceFactsAllocation,
    },
    provider_session::{
        WorthQueryCompletedSourceRead, WorthQueryManagedGraphWorkSession,
        WorthQueryObservedGraphReadWork,
    },
};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_query_admission::facade::application_query::WorthQueryAdmittedApplicationQueryParameters as Parameters;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_installation::facade::WorthQueryInstalledManagedIndexParent;
use worth_relational::facade::runtime::{
    ManagedIndexSourceObservation, ManagedIndexSourcePreparationDenial,
};

#[allow(clippy::too_many_arguments)]
pub fn select<'a, 'request, 'authority, S, I>(
    execution: &ExecutionRequest<'request, 'authority>,
    application: &'a crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<S>,
    access: &SourceQueryReaderAccess<'_, S>,
    parent: &'a WorthQueryManagedGraphWorkSession,
    request: &'a WorthQueryRequestScope,
    association: &WorthQueryInstalledManagedIndexParent,
    selector: &WorthQueryObservedScopeSelector,
    adapter: &Arc<dyn InstalledIndexProvider<S, I>>,
    probe: &AspectValue,
    parameters: &Parameters,
    governance: &WorthQueryApplicationQueryGovernance,
    allocation: &Arc<SourceFactsAllocation>,
    audience: Option<&RowAudience>,
    native: &mut ApplicationQueryNativeAccess<'_>,
) -> Result<ManagedSelectionLease<'a, 'request, 'authority>, Denial>
where
    S: ApplicationSchema + 'static,
    I: ApplicationManagedIndexBinding<S>,
{
    if association.access_contract().meaning().parent_graph().requires_row_audience()
        != audience.is_some()
    {
        return Err(Denial::ForeignAssociation);
    }
    let (source, material, authorization) = read_source::<S, I>(
        execution,
        access,
        parent,
        association,
        selector,
        adapter,
        allocation,
        audience,
        native,
    )?;
    let local_nodes;
    let (rows, nodes, bindings, shared) = match &material {
        IndexSource::Shared(observation) => {
            let root = ManagedSourceRoot::<S, I>::from_payload(observation.payload().as_ref())
                .filter(|root| root.is_installed_by(adapter))
                .ok_or(Denial::ForeignAssociation)?;
            (
                &root.rows,
                &root.nodes,
                &root.bindings,
                Some((root, observation)),
            )
        }
        IndexSource::Audience(rows) => {
            let bindings = application.installed_schema().value_bindings();
            local_nodes = adapter
                .build(execution, rows.owner(), rows.view(bindings, None), None)
                .map_err(Denial::Work)?;
            (rows, &local_nodes, bindings, None)
        }
    };
    let purpose = purpose::start(
        execution,
        application,
        parent,
        request,
        association,
        Arc::clone(&source),
        allocation,
    )?;
    let frame =
        crate::domain_computation::primary_graph::access_strategy::coverage::CoverageFrame::public(
            rows.view(bindings, None),
            nodes,
            rows,
            probe,
            parent,
            association.access_contract().meaning().match_posture(),
        );
    let (selection, callback) = purpose
        .call(|actual| adapter.candidates(actual, frame))
        .map_err(Denial::Session)?
        .map_err(Denial::Work)?;
    let slots = super::invocation::controlled(execution, |control| selection.receive(
        frame, adapter.coverage_authority(),
        association.definition().parts().membership != worth_query_declaration::facade::application_query::ApplicationManagedIndexMembership::Candidates,
        control,
    )).map_err(Denial::Work)?;
    let proof = purpose.complete(callback).map_err(Denial::Session)?;
    if audience.is_some() {
        return ManagedSelectionLease::issue_maintained(
            proof,
            parent,
            request,
            association,
            source,
            None,
            rows,
            slots,
            None,
            allocation,
            adapter.coverage_authority().clone(),
        )
        .map_err(Denial::Selection);
    }
    let (root, observation) = shared.ok_or(Denial::ForeignAssociation)?;
    let authorization = authorization.ok_or(Denial::ForeignAssociation)?;
    let influence = super::realized_footprint::capture(
        execution,
        &proof,
        super::realized_footprint::CaptureInput {
            parent,
            request,
            association,
            source: &source,
            root,
            observation: &observation,
            parameters,
            governance,
            probe,
            selected: &slots,
            allocation,
        },
    )
    .map_err(Denial::Selection)?;
    let storage = MaterialCompletion::new(execution, allocation);
    storage.arc::<ManagedSourceRead>()?;
    let expectation = Arc::new(ManagedSourceRead::new(
        *association
            .access_contract()
            .graph_obligations()
            .identity()
            .bytes(),
        selector.subject(),
        Arc::clone(observation),
        Arc::clone(allocation),
        influence,
        *parameters.identity().bytes(),
        authorization,
    ));
    let dependencies =
        super::source_dependencies::capture_maintained(execution, expectation, allocation)
            .map_err(Denial::SourceCompletion)?;
    ManagedSelectionLease::issue_maintained(
        proof,
        parent,
        request,
        association,
        source,
        Some(Arc::clone(observation)),
        &root.rows,
        slots,
        Some(dependencies),
        allocation,
        adapter.coverage_authority().clone(),
    )
    .map_err(Denial::Selection)
}

enum IndexSource<Shared = Arc<ManagedIndexSourceObservation>> {
    Shared(Shared),
    Audience(PersistentSourceRows),
}

#[allow(clippy::too_many_arguments)]
fn read_source<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    parent: &WorthQueryManagedGraphWorkSession,
    association: &WorthQueryInstalledManagedIndexParent,
    selector: &WorthQueryObservedScopeSelector,
    adapter: &Arc<dyn InstalledIndexProvider<S, I>>,
    allocation: &Arc<SourceFactsAllocation>,
    audience: Option<&RowAudience>,
    native: &mut ApplicationQueryNativeAccess<'_>,
) -> Result<
    (
        Arc<WorthQueryCompletedSourceRead>,
        IndexSource,
        Option<Arc<crate::domain_computation::primary_graph::application_attempt::SourceReadAuthorization>>,
    ),
    Denial,
> {
    let application = access.application;
    let graph = application
        .primary_graph()
        .ok_or(Denial::ForeignAssociation)?;
    let program = graph
        .layout_ref()
        .managed_source(&adapter.installed().definition().parts().name)
        .ok_or(Denial::ForeignAssociation)?;
    let parent_context = parent
        .retain_query_source_context()
        .map_err(Denial::GraphRead)?;
    access.with_same_scope_plan::<SourceBinding<S, I>, _, Denial>(
        execution,
        selector,
        parent_context.principal(),
        allocation,
        native,
        |plan, native| {
            if !adapter.installed().admits_source(plan.query)
                || !matches!(
                    plan.governance,
                    super::super::disclosure::WorthQueryApplicationQueryGovernance::Public
                )
                || plan.retain_expression_context
                || plan.query.graph_obligations().identity()
                    != association.access_contract().source_obligation()
            {
                return Err(Denial::ForeignAssociation);
            }
            let binding = plan.query.binding_observation().cloned().ok_or(Denial::ForeignAssociation)?;
            let source_identity = *plan.query.identity().as_bytes();
            let context = plan
                .graph_work
                .retain_query_source_context()
                .map_err(Denial::GraphRead)?;
            let (material, _, proof) = if access.head_security.is_some() {
                execute_authorized_read(execution, application, &plan, |runtime, _, source_plan| {
                    let permission = application
                        .require_read_at_selected_truth(execution, runtime, source_plan)
                        .map_err(|cause| Denial::from(SourceQueryObservationStop::Preparation {
                            phase: SourceQueryPreparationPhase::Permission,
                            cause: WorthQueryApplicationQueryAdmissionDenial::from_authorization(cause),
                        }));
                    Ok(permission.and_then(|()| {
                        observe_material(
                            execution, runtime, source_plan.basis.snapshot_handle(), program,
                            selector.subject(), source_plan.graph_work.identity(), adapter,
                            application.installed_schema().value_bindings(),
                            source_plan.controls.maximum_result_count().get(), audience,
                        )
                    }))
                })
                .map_err(|denial| {
                    SourceQueryObservationStop::Read(WorthQueryAdmittedOneShotStop::Execution(
                        map_authorized_read_denial(denial, plan.query.name()),
                    ))
                })?
            } else {
                execute_selected_authorized_body_with_native_access(
                    execution,
                    application,
                    &plan,
                    native,
                    |runtime, _, source_plan| {
                        Ok(observe_material(
                        execution, runtime, source_plan.basis.snapshot_handle(), program,
                        selector.subject(), plan.graph_work.identity(), adapter,
                        application.installed_schema().value_bindings(),
                            source_plan.controls.maximum_result_count().get(), audience,
                    ))
                    },
                )
                .map_err(|stop| {
                    SourceQueryObservationStop::Read(map_selected_read_stop(stop, plan.query.name()))
                })?
            };
            let (material, observed_work) = material?;
            let storage = MaterialCompletion::new(execution, allocation);
            storage.work(1)?;
            let material = match material {
                IndexSource::Shared(observation) => {
                    storage.arc::<ManagedIndexSourceObservation>()?;
                    IndexSource::Shared(Arc::new(observation))
                }
                IndexSource::Audience(rows) => IndexSource::Audience(rows),
            };
            let release = plan.basis.release();
            let completion = plan
                .graph_work
                .complete_query_read(
                    proof,
                    observed_work,
                    release,
                )
                .map_err(Denial::GraphRead)?;
            let terminal = completion
                .into_managed_source(context, execution, allocation, |units| storage.work(units))?
                .ok_or(Denial::ForeignAssociation)?;
            let authorization = if audience.is_none() {
                Some(crate::domain_computation::primary_graph::application_attempt::SourceReadAuthorization::complete(
                    execution, &terminal, binding, source_identity, plan.authorization, &application.authorization, allocation,
                ).map_err(Denial::NativeAdmission)?.ok_or(Denial::ForeignAssociation)?)
            } else {
                None
            };
            storage.arc::<WorthQueryCompletedSourceRead>()?;
            Ok((Arc::new(terminal), material, authorization))
        },
    )
}
mod source_material;
use source_material::observe_material;
