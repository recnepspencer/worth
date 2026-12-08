//! Independently admit Source READ before borrowing an exact Native applied image.
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use crate::domain_computation::primary_graph::application_attempt::fact::source_read_authorization::applied::SourceReadAuthorizationAppliedExt;
use super::super::{source::occurrences::PersistentSourceRows, source_image::SourceBinding};
use super::*;
use crate::domain_computation::primary_graph::application_query::{
    authorized_read::execute_selected_authorized_body_with_native_access,
    one_shot::{map_selected_read_stop, outcome::material::MaterialCompletion},
    output_source_observation::SourceQueryObservationStop,
};

pub struct AdmittedSource {
    pub read: Arc<WorthQueryAppliedSourceRead>,
    pub material: Payload,
    pub support: AcquiredSourceSupport,
    pub authorization: Arc<SourceReadAuthorization>,
    pub parameters: [u8; 32],
}
use crate::domain_computation::provider_session::WorthQueryObservedGraphReadWork;
use worth_relational::facade::runtime::{ManagedIndexSourceChanges, ManagedIndexSourceObservation};

pub(super) enum AcquiredSourceSupport {
    Physical(super::super::source::projection_support::AppliedSourceAcquisitionSupport),
    Maintained(Arc<ManagedIndexSourceObservation>, Arc<ManagedIndexSourceChanges>),
}

pub fn acquire<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    parent: &WorthQueryManagedGraphWorkSession,
    association: &WorthQueryInstalledManagedIndexParent,
    selector: &WorthQueryObservedScopeSelector,
    adapter: &Arc<dyn InstalledIndexProvider<S, I>>,
    before: &worth_relational::facade::runtime::RelationalPinnedRead,
    loan: &ManagedIndexAppliedSourceRead<'_>,
    compact_decision: bool,
    allocation: &Arc<SourceFactsAllocation>,
    native: &mut ApplicationQueryNativeAccess<'_>,
) -> Result<AdmittedSource, Denial> {
    let application = access.application;
    let graph = application
        .primary_graph()
        .ok_or(Denial::ForeignAssociation)?;
    let program = graph
        .layout_ref()
        .managed_source(&adapter.installed().definition().parts().name)
        .ok_or(Denial::ForeignAssociation)?;
    if program != loan.program() || selector.subject() != loan.scope() {
        return Err(Denial::ForeignAssociation);
    }
    let parent_context = parent
        .retain_query_source_context()
        .map_err(Denial::GraphRead)?;
    access.with_same_scope_plan_on::<SourceBinding<S, I>, _, Denial>(
        execution,
        selector,
        parent_context.principal(),
        allocation,
        Some((before, loan.candidate_pin())),
        None,
        native,
        |plan, native| {
            if !adapter.installed().admits_source(plan.query)
                || !matches!(
                    plan.governance,
                    super::super::super::disclosure::WorthQueryApplicationQueryGovernance::Public
                )
                || plan.retain_expression_context
                || plan.query.graph_obligations().identity()
                    != association.access_contract().source_obligation()
            {
                return Err(Denial::ForeignAssociation);
            }
            let binding = plan
                .query
                .binding_observation()
                .cloned()
                .ok_or(Denial::ForeignAssociation)?;
            let source_identity = *plan.query.identity().as_bytes();
            let context = plan
                .graph_work
                .retain_query_source_context()
                .map_err(Denial::GraphRead)?;
            let (physical, _, proof) = execute_selected_authorized_body_with_native_access(
                execution,
                application,
                &plan,
                native,
                |runtime, _, source_plan| {
                    if compact_decision {
                        let snapshot = source_plan.basis.snapshot_handle();
                        let root = (|| {
                            let Some(before) =
                                runtime.read_truth().observe_managed_index_source_if_ready(
                                    execution,
                                    snapshot,
                                    program,
                                    loan.scope(),
                                )?
                            else {
                                return Ok(None);
                            };
                            Ok(loan
                                .prepare_maintained_root(execution)?
                                .map(|(material, changes)| (material, before, changes)))
                        })();
                        match root {
                            Ok(Some((material, before, changes))) => {
                                return Ok((|| {
                                    allocation.claim_arc::<ManagedIndexSourceObservation>(execution)?;
                                    allocation.claim_arc::<ManagedIndexSourceChanges>(execution)?;
                                    let count = changes.side(true).len().checked_add(changes.side(false).len())
                                        .ok_or(worth_relational::facade::transactions::RelationalExecutionDenialCause::ChargedBytesOverflow)?;
                                    allocation.claim_slice::<worth_relational::facade::identity::EntityId>(execution, count)?;
                                    Ok(AcquiredMaterial::Maintained(material, Arc::new(before), Arc::new(changes)))
                                })());
                            }
                            Ok(None) => {}
                            Err(cause) => return Ok(Err(Denial::NativeSource(cause))),
                        }
                    }
                    // READ admits this SourceBinding/principal/scope. Physical
                    // truth comes exclusively from the compiled applied loan.
                    Ok(loan
                        .rows(*execution)
                        .map_err(Denial::NativeSource)
                        .and_then(|rows| {
                            PersistentSourceRows::acquire_observed(
                                execution,
                                &rows,
                                source_plan.graph_work.identity(),
                                source_plan.query.read_graph(),
                                source_plan.controls.maximum_result_count().get(),
                            )
                            .map(AcquiredMaterial::Physical)
                            .map_err(|cause| Denial::NativeSource(cause.into_native()))
                        }))
                },
            )
            .map_err(|stop| {
                SourceQueryObservationStop::Read(map_selected_read_stop(stop, plan.query.name()))
            })?;
            let (material, work, support) = physical?.complete(
                execution, adapter, application.installed_schema.value_bindings(), loan,
            )?;
            let completion = plan
                .graph_work
                .complete_query_read(proof, work, plan.basis.release())
                .map_err(Denial::GraphRead)?;
            let terminal = completion
                .into_applied_source(context, loan, execution, allocation)?
                .ok_or(Denial::ForeignAssociation)?;
            let authorization = SourceReadAuthorization::complete_applied(
                execution,
                &terminal,
                binding,
                source_identity,
                plan.authorization,
                &application.authorization,
                allocation,
            )
            .map_err(Denial::NativeAdmission)?
            .ok_or(Denial::ForeignAssociation)?;
            MaterialCompletion::new(execution, allocation).arc::<WorthQueryAppliedSourceRead>()?;
            Ok(AdmittedSource {
                read: Arc::new(terminal),
                material,
                support,
                authorization,
                parameters: *plan.parameters.identity().bytes(),
            })
        },
    )
}

enum AcquiredMaterial {
    Maintained(Payload, Arc<ManagedIndexSourceObservation>, Arc<ManagedIndexSourceChanges>),
    Physical(
        (
            PersistentSourceRows,
            WorthQueryObservedGraphReadWork,
            super::super::source::projection_support::SourceProjectionSupport,
        ),
    ),
}

impl AcquiredMaterial {
    fn complete<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>>(
        self,
        execution: &ExecutionRequest<'_, '_>,
        adapter: &Arc<dyn InstalledIndexProvider<S, I>>,
        bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
        loan: &ManagedIndexAppliedSourceRead<'_>,
    ) -> Result<
        (
            Payload,
            WorthQueryObservedGraphReadWork,
            AcquiredSourceSupport,
        ),
        Denial,
    > {
        match self {
            Self::Maintained(material, before, changes) => Ok((
                material,
                WorthQueryObservedGraphReadWork {
                    examined_candidates: 0,
                    projected_records: 0,
                    projected_fields: 0,
                    relation_records_examined: 0,
                    ordering_comparisons: 0,
                },
                AcquiredSourceSupport::Maintained(before, changes),
            )),
            Self::Physical((rows, work, support)) => {
                let support = support
                    .seal(execution, loan.candidate_pin())
                    .map_err(|cause| Denial::NativeSource(cause.into_native()))?;
                let nodes = adapter
                    .build(execution, rows.owner(), rows.view(bindings, None), None)
                    .map_err(Denial::Work)?;
                let material = super::super::source::service::retain_root(
                    execution,
                    adapter.clone(),
                    bindings.clone(),
                    rows,
                    nodes,
                )
                .map_err(Denial::NativeSource)?;
                Ok((material, work, AcquiredSourceSupport::Physical(support)))
            }
        }
    }
}
