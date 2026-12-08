//! The decision reader's actual Parent and Source admissions share its Native borrow.
mod decision;
use super::{
    execution::ProviderExecutionDenial as Denial,
    receiver::{BoundPlan, ResultValue},
};
use crate::domain_computation::primary_graph::{
    application_query::{
        authorized_read::execute_selected_authorized_body_with_native_access,
        one_shot::{
            self,
            outcome::{
                complete_one_shot,
                material::{retain_scope, MaterialCompletion},
                CompletedOneShotRead,
            },
        },
        output_source_observation::{SourceQueryObservationStop, SourceQueryReaderAccess},
        read_execution::{self, read_plan::ReadPlan, OneShotReadWorkObservation, ReadInterruption},
        ApplicationQueryNativeAccess, WorthQueryApplicationProjection,
    },
    source_facts::SourceFactsAllocation,
};
pub use decision::{fold::fold_decision, DecisionSource};
pub(crate) use decision::{read_decision, DecisionEntityRoot, DecisionRows};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::{
    application_query::ApplicationQueryBinding, application_schema::ApplicationSchema,
};

fn read<S, B>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    plan: BoundPlan<'_, S, B>,
    association: worth_query_installation::facade::WorthQueryInstalledManagedIndexParent,
    native: &mut ApplicationQueryNativeAccess<'_>,
    allocation: &Arc<SourceFactsAllocation>,
) -> Result<CompletedOneShotRead<B::Query, ResultValue<S, B>>, Denial>
where
    S: ApplicationSchema + 'static,
    B: ApplicationQueryBinding<S>,
    ResultValue<S, B>: WorthQueryApplicationProjection<S, B::Query>,
{
    if plan.query.read_graph().requires_row_audience() {
        return Err(Denial::ForeignAssociation);
    }
    let application = access.application;
    let selector = retain_scope(execution, plan.scope, plan.query.name()).map_err(|cause| {
        SourceQueryObservationStop::Read(super::super::WorthQueryAdmittedOneShotStop::Execution(
            cause,
        ))
    })?;
    let adapter = application
        .managed_indexes
        .executor(execution, &association, allocation)?
        .ok_or(Denial::ForeignAssociation)?;
    let probe = parent_probe::<S, B>(execution, &plan, &association, allocation)?;
    let lease = adapter.select_admitted(
        execution,
        application,
        access,
        &plan.graph_work,
        plan.controls.request_scope(),
        &association,
        &selector,
        probe,
        &plan.parameters,
        &plan.governance,
        allocation,
        None,
        native,
    )?;
    let rows = lease
        .rows(&plan.graph_work, plan.controls.request_scope())
        .map_err(Denial::Selection)?;
    let spent = OneShotReadWorkObservation::new();
    let (raw, authorization, proof) = execute_selected_authorized_body_with_native_access(
        execution,
        application,
        &plan,
        native,
        |runtime, layout, plan| {
            let mut read = ReadPlan::of(plan);
            read.managed_rows = Some(rows);
            read.material_source = Some(allocation);
            let mut raw = read_execution::read_bounded_plan_rows(
                runtime,
                execution,
                layout,
                &read,
                Some(&spent),
                ReadInterruption::Query(plan.controls.request_scope()),
                None,
            )?;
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
        },
    )
    .map_err(|cause| {
        SourceQueryObservationStop::Read(one_shot::map_selected_read_stop(cause, plan.query.name()))
    })?;
    lease
        .rows(&plan.graph_work, plan.controls.request_scope())
        .map_err(Denial::Selection)?;
    drop(lease);
    one_shot::settle_admitted_read(
        &spent,
        complete_one_shot(execution, application, plan, raw, authorization, proof),
    )
    .map_err(|cause| Denial::SourceRead(SourceQueryObservationStop::Read(cause)))
}

pub(super) fn parent_probe<'p, S, B>(
    execution: &ExecutionRequest<'_, '_>,
    plan: &'p BoundPlan<'_, S, B>,
    association: &worth_query_installation::facade::WorthQueryInstalledManagedIndexParent,
    allocation: &Arc<SourceFactsAllocation>,
) -> Result<&'p worth_foundational::facade::AspectValue, Denial>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
{
    let parameter = &association
        .access_contract()
        .meaning()
        .parent_graph()
        .managed_index_selection()
        .ok_or(Denial::ForeignAssociation)?
        .parts()
        .probe_parameter;
    let units = parameter.len().checked_add(1)
        .and_then(|width| width.checked_mul(plan.parameters.bindings().len()))
        .and_then(|units| u64::try_from(units).ok())
        .ok_or(worth_relational::facade::transactions::RelationalExecutionDenialCause::WorkCounterOverflow)?;
    MaterialCompletion::new(execution, allocation).work(units)?;
    plan.parameters
        .bindings()
        .iter()
        .find(|(name, _)| name.as_ref() == parameter.as_str())
        .map(|(_, value)| value)
        .ok_or(Denial::ForeignAssociation)
}

pub fn admit_parent<S, B>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    plan: &BoundPlan<'_, S, B>,
    native: &mut ApplicationQueryNativeAccess<'_>,
    allocation: &Arc<SourceFactsAllocation>,
) -> Result<worth_query_installation::facade::WorthQueryInstalledManagedIndexParent, Denial>
where
    S: ApplicationSchema + 'static,
    B: ApplicationQueryBinding<S>,
    ResultValue<S, B>: WorthQueryApplicationProjection<S, B::Query>,
{
    let application = access.application;
    let storage = MaterialCompletion::new(execution, allocation);
    let binding = application
        .installed_schema()
        .installed_query_binding::<B>()
        .map_err(SourceQueryObservationStop::Installation)?;
    let association = application.installed_schema().installed_managed_index_parent(&binding,
        &mut |units, bytes| { storage.work(units)?; allocation.claim(execution, bytes) })
        .map_err(|cause| match cause {
            worth_query_installation::facade::WorthQueryInstalledQueryBindingAdmissionStop::Admission(cause) => Denial::Execution(cause),
            _ => Denial::ForeignAssociation,
        })?.ok_or(Denial::ForeignAssociation)?;
    one_shot::plan_admission::validate_one_shot_plan_with_native_access(
        execution,
        application,
        plan,
        native,
    )
    .map_err(|cause| {
        SourceQueryObservationStop::Read(super::super::WorthQueryAdmittedOneShotStop::Execution(
            cause,
        ))
    })?;
    // Parent READ must be current before any provider call. This is the same
    // selected security receiver that surrounds the subsequent projection.
    execute_selected_authorized_body_with_native_access(
        execution,
        application,
        plan,
        native,
        |_, _, _| Ok(()),
    )
    .map_err(|cause| {
        SourceQueryObservationStop::Read(one_shot::map_selected_read_stop(cause, plan.query.name()))
    })?;
    Ok(association)
}

/// The already resolved selected Source consumes the same Native transport.
pub fn read_source_admitted<S, B>(
    execution: &ExecutionRequest<'_, '_>,
    access: &SourceQueryReaderAccess<'_, S>,
    plan: BoundPlan<'_, S, B>,
    native: &mut ApplicationQueryNativeAccess<'_>,
) -> Result<CompletedOneShotRead<B::Query, ResultValue<S, B>>, SourceQueryObservationStop>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
    ResultValue<S, B>: WorthQueryApplicationProjection<S, B::Query>,
{
    use super::denial::{managed_index_denial, ReceiverCause};
    let storage_stop =
        |cause: worth_relational::facade::transactions::RelationalExecutionDenialCause| {
            SourceQueryObservationStop::Read(crate::domain_computation::primary_graph::application_query::WorthQueryAdmittedOneShotStop::Admission(worth_relational::facade::mvcc::CompanionPreflightStop::Execution(cause)))
        };
    let allocation = SourceFactsAllocation::open(execution).map_err(storage_stop)?;
    let result = admit_parent::<S, B>(execution, access, &plan, native, &allocation).and_then(
        |association| read::<S, B>(execution, access, plan, association, native, &allocation),
    );
    result.map_err(|cause| {
        match managed_index_denial(ReceiverCause::Provider(cause), Some(allocation))
            .retain(execution)
        {
            Ok(cause) => SourceQueryObservationStop::ManagedIndex(cause),
            Err(cause) => storage_stop(cause),
        }
    })
}
