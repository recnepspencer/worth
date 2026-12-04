//! Cold reconstruction of the kinds derived from relation membership (incoming
//! aggregates and reachability closures): the same cold projection, funded
//! through the selected serial or packet owner.
use super::{
    changes::ChangedRecords, request_payment, root_view::IndexRootView,
    work::{MaintenanceAdmissionRefusal, MaintenanceWork},
};
use crate::branch::indexes::data::{
    DerivedIndexDefinition, DerivedIndexEntries, DerivedIndexMaintenanceBudget,
};
use crate::contracts::execution::{
    denial_cause::RelationalExecutionDenialCause as Cause, packet_memory::PacketKernelContext,
    read_only_packets::PacketBudgetDenial,
};
use crate::contracts::indexes::data::maintenance::DerivedIndexMaintenanceDenialKind as Denial;
use crate::contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane;
use crate::indexes::projected_field_values::IndexProjectionSource;
use worth_execution::{ExecutionRequest, MapKernelFailure};
use worth_relational_branch::internal_port::indexes::data::allocation_accounting::DerivedIndexEntriesOwnerPort as _;

const BUDGET: DerivedIndexMaintenanceBudget = DerivedIndexMaintenanceBudget {
    maximum_work_units: None,
    maximum_cold_record_slots: None,
    maximum_derived_rows: None,
};

pub(in super::super) fn serial(
    lane: &ReconstructionLane<'_>,
    execution: &ExecutionRequest<'_, '_>,
    projection: &IndexProjectionSource<'_>,
    definition: &DerivedIndexDefinition,
) -> Result<DerivedIndexEntries, Cause> {
    request_payment::run(execution, BUDGET, |work| {
        project(lane, execution, projection, definition, work)
    })
    .map(|(prepared, _)| prepared.value)
    .map_err(|denial| cause(denial.kind))
}

pub(in super::super) fn packet(
    lane: &ReconstructionLane<'_>,
    execution: &ExecutionRequest<'_, '_>,
    projection: &IndexProjectionSource<'_>,
    definition: &DerivedIndexDefinition,
    context: &mut PacketKernelContext<'_, '_, '_>,
) -> Result<DerivedIndexEntries, MapKernelFailure<PacketBudgetDenial>> {
    let mut stopped = None;
    let mut pay = |units, bytes| {
        context
            .checkpoint(units)
            .and_then(|()| context.claim_scratch(bytes))
            .map_err(|failure| {
                stopped = Some(failure);
                MaintenanceAdmissionRefusal
            })
    };
    let result = project(
        lane,
        execution,
        projection,
        definition,
        &mut MaintenanceWork::admitted(BUDGET, &mut pay),
    );
    let entries = result.map_err(|denial| {
        stopped.unwrap_or_else(|| {
            MapKernelFailure::Domain(PacketBudgetDenial::ReadRequest(cause(denial)))
        })
    })?;
    context.claim_result(entries.owned_retained_bytes())?;
    Ok(entries)
}

fn project(
    lane: &ReconstructionLane<'_>,
    execution: &ExecutionRequest<'_, '_>,
    projection: &IndexProjectionSource<'_>,
    definition: &DerivedIndexDefinition,
    work: &mut MaintenanceWork<'_, '_, '_>,
) -> Result<DerivedIndexEntries, Denial> {
    let view = IndexRootView::from_projection(projection.view())?;
    let records = ChangedRecords::cold(lane, &view, execution, work)?;
    super::cold_projection::project(lane, execution, definition, &view, &records, work)
}

fn cause(denial: Denial) -> Cause {
    match denial {
        Denial::Execution(cause) => cause,
        Denial::WorkBudgetExceeded => Cause::WorkCounterOverflow,
        _ => Cause::ContentInconsistency,
    }
}
