//! Fresh public Source READ precedes the existing managed-provider purpose.
mod checkpoint;
pub(super) mod audience;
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
    let ready = audience.map(|audience| audience::find_ready(
        execution, access, parent, association, adapter, audience,
    )).transpose()?.flatten();
    let (source, material, authorization) = read_source::<S, I>(
        execution,
        access,
        parent,
        association,
        selector,
        adapter,
        allocation,
        audience.map(|audience| DisclosedSourceInput { audience, ready }),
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
        IndexSource::ReadyAudience(image) => (
            &image.rows,
            &image.nodes,
            application.installed_schema().value_bindings(),
            None,
        ),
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
    ReadyAudience(Arc<super::retention::audience::AudienceIndexImage>),
}

struct DisclosedSourceInput<'a> {
    audience: &'a RowAudience,
    ready: Option<Arc<super::retention::audience::AudienceIndexImage>>,
}

mod source_read;
use source_read::read_source;
pub(in crate::domain_computation::primary_graph::application_query) use source_read::AudienceSource;

mod source_material;
use source_material::observe_material;
