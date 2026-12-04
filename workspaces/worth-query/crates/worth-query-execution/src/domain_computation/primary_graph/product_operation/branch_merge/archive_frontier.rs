//! Retained history an archive stands on, authenticated by the World and Native
//! owners that retain it.

use worth_execution::ExecutionRequest;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::branch::{
    RecordedRelationalComponentTarget, RelationalRecordedComponentRefusal,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_runtime_world::facade::ProductBranchObservation;

use super::archive_import::WorthQueryArchivedOrigin;
use super::{custody, Denial};
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;
use {
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

pub fn archive_program_epoch<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    target: &ProductBranchObservation,
) -> Result<[u8; 32], Denial> {
    custody::selected_program(application, phase, target)?
        .map(|program| *program.revision().as_bytes())
        .ok_or(Denial::ProgramVersionMismatch)
}

/// The sealed Native commit an observed World commit selected.
pub(super) fn retained_fingerprint(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    observed: &ProductBranchObservation,
) -> Result<[u8; 32], Denial> {
    let component = runtime
        .owner_component_services()
        .basis_port()
        .export_recorded_retained_component(execution, observed.basis().relational_basis())
        .map_err(|cause| match cause {
            RelationalRecordedComponentRefusal::Request(cause) => Denial::Read(cause),
            _ => Denial::HistoryUnavailable,
        })?;
    match component.target() {
        RecordedRelationalComponentTarget::Canonical(commit) => Ok(*commit.artifact_digest()),
        _ => Err(Denial::HistoryUnavailable),
    }
}

/// The ancestor of `target` at `origin`, while it selects the exact sealed
/// Native commit the archive names. Any other Home's history refuses: a
/// coordinate alone never authenticates one.
pub fn admit_review_archive_frontier<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    target: &ProductBranchObservation,
    origin: WorthQueryArchivedOrigin,
    fingerprint: &[u8; 32],
) -> Result<ProductBranchObservation, Denial> {
    let execution = phase.checked_execution_request_for(application.product_runtime())?;
    let port = home_world_ports(application).branch_port();
    let origin = (origin.home, origin.commit);
    let ancestor = port
        .observe_archive_ancestor(&execution, target, origin)
        .map_err(|cause| match Denial::from(cause) {
            Denial::HistoryUnavailable | Denial::EmptyIntersection => {
                Denial::ReviewArchiveFrontierMissing
            }
            cause => cause,
        })?;
    let provider = application.inner.runtime.primary_provider_ref();
    provider.graph_ref().with_runtime(&execution, |runtime| {
        match &retained_fingerprint(runtime, &execution, &ancestor)? == fingerprint {
            true => Ok(ancestor),
            false => Err(Denial::ReviewArchiveFrontierMissing),
        }
    })
}
