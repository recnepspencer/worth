//! Admit and complete the installed Source against the exact selected basis.
use super::*;

/// Limits an internal positioned Source read to one installed Parent's row audience.
pub(in crate::domain_computation::primary_graph::application_query) struct AudienceSource<'a> {
    association: &'a WorthQueryInstalledManagedIndexParent,
    audience: &'a RowAudience,
}

impl AudienceSource<'_> {
    pub(in crate::domain_computation::primary_graph::application_query) fn admits(
        &self,
        query: &worth_query_installation::facade::WorthQueryInstalledApplicationQueryIdentity,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> bool {
        let meaning = self.association.access_contract().meaning();
        meaning.parent_graph().requires_row_audience()
            && meaning.source_query() == query
            && self.audience.matches_security(snapshot)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn read_source<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    parent: &WorthQueryManagedGraphWorkSession,
    association: &WorthQueryInstalledManagedIndexParent,
    selector: &WorthQueryObservedScopeSelector,
    adapter: &Arc<dyn InstalledIndexProvider<S, I>>,
    allocation: &Arc<SourceFactsAllocation>,
    disclosed: Option<DisclosedSourceInput<'_>>,
    native: &mut ApplicationQueryNativeAccess<'_>,
) -> Result<
    (
        Arc<WorthQueryCompletedSourceRead>,
        IndexSource,
        Option<Arc<crate::domain_computation::primary_graph::application_attempt::SourceReadAuthorization>>,
    ),
    Denial,
>{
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
    let audience = disclosed.as_ref().map(|input| input.audience);
    let ready = disclosed.and_then(|input| input.ready);
    let audience_source = audience.map(|audience| AudienceSource {
        association,
        audience,
    });
    access.with_same_scope_plan::<SourceBinding<S, I>, _, Denial>(
        execution,
        selector,
        parent_context.principal(),
        allocation,
        audience_source.as_ref(),
        native,
        |plan, native| {
            if !adapter.installed().admits_source(plan.query)
                || !matches!(
                    plan.governance,
                    WorthQueryApplicationQueryGovernance::Public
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
                    let permission = if audience_source.is_some() {
                        // The material reader intersects selected-truth and current row reach.
                        Ok(())
                    } else {
                        application.require_read_at_selected_truth(execution, runtime, source_plan)
                    }
                        .map_err(|cause| Denial::from(SourceQueryObservationStop::Preparation {
                            phase: SourceQueryPreparationPhase::Permission,
                            cause: WorthQueryApplicationQueryAdmissionDenial::from_authorization(cause),
                        }));
                    Ok(permission.and_then(|()| {
                        if let Some(image) = ready {
                            return Ok((IndexSource::ReadyAudience(image), checkpoint::no_source_io()));
                        }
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
                IndexSource::ReadyAudience(image) => IndexSource::ReadyAudience(image),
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
