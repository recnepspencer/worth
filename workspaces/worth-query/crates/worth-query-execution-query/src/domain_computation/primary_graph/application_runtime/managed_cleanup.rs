//! Ordinary inspection and logical discharge after the live release handoff.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use worth_foundational::facade::ManagedCleanupObligationIdentity;
use worth_query_installation::facade::ApplicationSchema;
use {
    crate::domain_computation::primary_graph::query_obligations::*,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn managed_run_obligations(&self) -> Vec<QueryManagedRunObligation> {
        self.installed_program_support()
            .map(|support| support.lifecycle().managed_run_obligations())
            .unwrap_or_default()
    }
    pub fn discharge_managed_run(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        identity: worth_foundational::facade::ManagedRunObligationIdentity,
    ) -> Result<(), QueryObligationDenial> {
        let request = phase
            .checked_execution_request_for(&self.runtime.product_runtime)
            .map_err(|_| QueryObligationDenial::StaleIncarnation)?;
        use worth_query_execution_runtime::facade::ports::ExecutionRuntimeManagedRunCustodyPort as _;
        self.runtime
            .execution()
            .managed_run_custody()
            .flush(&request)?;
        self.installed_program_support()
            .ok_or(QueryObligationDenial::SupportUnavailable)?
            .lifecycle()
            .discharge_managed_run(&request, identity)
    }
    /// Pending conditional continuation DATA; execution still needs fresh admission.
    pub fn conditional_decision_obligations(&self) -> Vec<QueryConditionalDecision> {
        self.installed_program_support()
            .map(|support| support.lifecycle().conditional_decisions())
            .unwrap_or_default()
    }
    pub fn managed_cleanup_obligations(&self) -> Vec<QueryManagedCleanupObligation> {
        self.installed_program_support()
            .map(|support| support.lifecycle().managed_cleanup_obligations())
            .unwrap_or_default()
    }
    /// Read-only check whether the durable obligation row at `original`'s
    /// acquire position is currently active (not discharged) in this Home.
    pub fn is_output_demand_retained(
        &self,
        original: &crate::domain_computation::primary_graph::application_contribution::WorthQueryOriginalOutputDemand,
    ) -> bool {
        self.installed_program_support().is_some_and(|support| {
            support
                .obligation_history()
                .output_demand_retained(original.acquire_position())
        })
    }
    /// Discharges only the logical obligation. This never changes World's business fate.
    pub fn discharge_managed_cleanup(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        identity: ManagedCleanupObligationIdentity,
    ) -> Result<(), QueryObligationDenial> {
        let request = phase
            .checked_execution_request_for(&self.runtime.product_runtime)
            .map_err(|_| QueryObligationDenial::StaleIncarnation)?;
        self.installed_program_support()
            .ok_or(QueryObligationDenial::SupportUnavailable)?
            .lifecycle()
            .discharge_managed_cleanup(&request, identity)
    }
}
