//! Host's management entrance to the installed World's original owner.
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryProductBranchCreationDenial, WorthQueryProductBranchCreationOutcome,
};
use crate::domain_computation::primary_graph::{
    product_activation::inspect_selected_program, WorthQueryPrimaryGraphApplicationRuntime,
    WorthQuerySelectedProgramInspectionDenial,
};
use worth_execution::ExecutionRequest;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductRuntimeInternalPort as _, WorthQueryProductWorldPorts,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::{
    ProductBranchCreationIntent, ProductBranchObservation, RuntimeWorldCancellationToken,
    RuntimeWorldRetainedBranchAdmissionDenial,
};

pub fn home_world_ports<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
) -> &WorthQueryProductWorldPorts {
    application.inner.runtime.product_runtime_ref().owner_ref()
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
    let runtime = application.inner.runtime.product_runtime_ref();
    let program = if runtime.owner_ref().owns_memory_world() {
        if source.owner_identity() != runtime.owner_ref().owner_identity() {
            use worth_runtime_world::facade::{
                RuntimeWorldBranchAdmissionDenial, RuntimeWorldServiceDenial,
            };
            return Err(Denial::Admission(
                RuntimeWorldRetainedBranchAdmissionDenial::Branch(
                    RuntimeWorldServiceDenial::Denied(
                        RuntimeWorldBranchAdmissionDenial::ForeignOwner,
                    ),
                ),
            ));
        }
        execution.consult().map_err(|stop| {
            Denial::Admission(RuntimeWorldRetainedBranchAdmissionDenial::Request(stop))
        })?;
        Some(
            inspect_selected_program(
                execution,
                application.inner(),
                source.basis().relational_basis(),
            )
            .map_err(Denial::Program)?,
        )
    } else {
        None
    };
    let lineage = crate::domain_computation::runtime_ports::OutputLineageForkAdapter(
        application
            .inner
            .runtime
            .primary_provider_ref()
            .graph_ref()
            .output_lineage_ref()
            .clone(),
    );
    runtime
        .create_retained_product_branch(
            execution,
            source,
            program.as_ref().map(|program| program.revision()),
            intent,
            cancellation,
            &lineage,
        )
        .map_err(|cause| match cause {
            WorthQueryProductBranchCreationDenial::RetainedSource(cause) => {
                Denial::Admission(cause)
            }
            cause => Denial::Creation(cause),
        })
}
