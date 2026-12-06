//! Host's management entrance to the installed World's original owner.
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryProductBranchCreationDenial, WorthQueryProductBranchCreationOutcome,
};
use worth_execution::ExecutionRequest;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;

use worth_query_execution_runtime::facade::ports::{
    ProductRuntimeInternalPort as _, WorthQueryProductWorldPorts,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::{
    ProductBranchCreationIntent, ProductBranchObservation, RuntimeWorldCancellationToken,
    RuntimeWorldRetainedBranchAdmissionDenial,
};
use {
    crate::domain_computation::primary_graph::{
        product_activation::inspect_selected_program, WorthQueryPrimaryGraphApplicationRuntime,
    },
    worth_query_execution_contracts::facade::WorthQuerySelectedProgramInspectionDenial,
};

pub fn home_world_ports<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
) -> &WorthQueryProductWorldPorts {
    (&application.inner.product_runtime).owner_ref()
}

#[derive(Debug)]
pub enum WorthQueryRetainedBranchForkDenial {
    Admission(RuntimeWorldRetainedBranchAdmissionDenial),
    Program(WorthQuerySelectedProgramInspectionDenial),
    Creation(WorthQueryProductBranchCreationDenial),
}

worth_query_admission::query_denial_report!(
    WorthQueryRetainedBranchForkDenial,
    "query.host.retained_branch_fork", "The Home could not fork the retained branch.",
    match {
        Self::Admission(cause) => (from cause),
        Self::Program(cause) => (from cause),
        Self::Creation(cause) => (from cause),
    }
);

pub fn fork_home_retained_branch<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    source: &ProductBranchObservation,
    intent: ProductBranchCreationIntent,
    cancellation: &RuntimeWorldCancellationToken,
) -> Result<WorthQueryProductBranchCreationOutcome, WorthQueryRetainedBranchForkDenial> {
    use WorthQueryRetainedBranchForkDenial as Denial;
    let runtime = &application.inner.product_runtime;
    if source.owner_identity() != runtime.owner_ref().owner_identity() {
        use worth_runtime_world::facade::{
            RuntimeWorldBranchAdmissionDenial, RuntimeWorldServiceDenial,
        };
        return Err(Denial::Admission(
            RuntimeWorldRetainedBranchAdmissionDenial::Branch(RuntimeWorldServiceDenial::Denied(
                RuntimeWorldBranchAdmissionDenial::ForeignOwner,
            )),
        ));
    }
    // Retained forks still reserve their source cell. Share the current-head
    // fork's turn before either owner can stage a durable write on this source.
    let lane = application
        .inner
        .primary_provider
        .application_branch_commit_lane(source);
    let _turn = lane.enter();
    execution.consult().map_err(|stop| {
        Denial::Admission(RuntimeWorldRetainedBranchAdmissionDenial::Request(stop))
    })?;
    let program = inspect_selected_program(
        execution,
        application.inner(),
        source.basis().relational_basis(),
    )
    .map_err(Denial::Program)?;
    let lineage = std::sync::Arc::new(
        crate::domain_computation::runtime_ports::OutputLineageForkAdapter::new(
            application
                .inner
                .primary_provider
                .graph_ref()
                .output_lineage_ref(),
        ),
    );
    runtime
        .create_retained_product_branch(
            execution,
            source,
            Some(program.revision()),
            intent,
            cancellation,
            lineage,
        )
        .map_err(|cause| match cause {
            WorthQueryProductBranchCreationDenial::RetainedSource(cause) => {
                Denial::Admission(cause)
            }
            cause => Denial::Creation(cause),
        })
}
