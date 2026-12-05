//! Application-owned completion of product cleanup across Query and Bridge.

use worth_query_execution_runtime::facade::ports::ProductBranchOwnerCleanupInternalPort as _;
use worth_runtime_bridge::facade::BridgeConditionalDenial;

use crate::domain_computation::primary_graph::{
    conditional_operation::lifecycle::RetiredConditionalCustody,
    managed_bridge::conditional_owner::ConditionalOwner, WorthQueryPrimaryGraphApplicationRuntime,
};

use crate::domain_computation::execution_runtime::product_world::{
    OwnerCleanupRetirements, WorthQueryProductBranchOwnerCleanup,
    WorthQueryProductBranchOwnerCleanupDenial, WorthQueryProductBranchOwnerCleanupReceipt,
    WorthQueryProductBranchOwnerCleanupWork,
};

#[derive(Debug)]
pub enum WorthQueryApplicationProductBranchCleanupDenial {
    ObligationDischarge(
        crate::domain_computation::primary_graph::query_obligations::QueryObligationDenial,
    ),
    SignalBasisObservation(worth_signal::facade::branch::SignalBranchBasisObservationDenial),
    ConditionalRetirement(BridgeConditionalDenial),
    Product(WorthQueryProductBranchOwnerCleanupDenial),
}

/// Retains every owner needed to finish one product cleanup obligation.
#[must_use = "product cleanup must be completed or retained for retry"]
pub struct WorthQueryApplicationProductBranchCleanup {
    product: WorthQueryProductBranchOwnerCleanup,
    conditional: ConditionalOwner,
    release_conditionals: std::sync::Arc<dyn RetiredConditionalCustody>,
    obligations: Option<
        std::sync::Arc<
            crate::domain_computation::primary_graph::query_obligations::history::QueryObligationHistory,
        >,
    >,
}

impl std::fmt::Debug for WorthQueryApplicationProductBranchCleanup {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryApplicationProductBranchCleanup")
            .field("pending", &self.product.pending_work())
            .finish_non_exhaustive()
    }
}

impl WorthQueryApplicationProductBranchCleanup {
    pub(super) fn new<Schema: worth_query_installation::facade::ApplicationSchema>(
        product: WorthQueryProductBranchOwnerCleanup,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Self {
        Self {
            product,
            conditional: application.inner.bridge.conditional_operations(),
            obligations: application
                .installed_program_support()
                .map(|support| support.obligation_history()),
            release_conditionals: application.conditional_cleanup.routes.retirement_port(),
        }
    }

    pub fn pending_work(&self) -> Vec<WorthQueryProductBranchOwnerCleanupWork> {
        self.product.pending_work()
    }

    pub fn retry(
        self,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReceipt,
        WorthQueryApplicationProductBranchCleanupFailure,
    > {
        self.retry_under_home_policy(None)
    }

    /// Retries with freshly admitted Home funding and the caller's stop controls.
    pub fn retry_with_scope(
        self,
        scope: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReceipt,
        WorthQueryApplicationProductBranchCleanupFailure,
    > {
        self.retry_under_home_policy(Some(scope))
    }

    fn retry_under_home_policy(
        self,
        scope: Option<
            &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        >,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReceipt,
        WorthQueryApplicationProductBranchCleanupFailure,
    > {
        let mut retirements = OwnerCleanupRetirements::default();
        self.product
            .with_retry_request(scope, |execution| {
                self.retry_admitted(execution, &mut retirements)
            })
            .map_err(WorthQueryApplicationProductBranchCleanupDenial::Product)
            .and_then(|outcome| outcome)
            .map_err(|denial| self.failed(denial))
    }

    /// Retries every cleanup owner under this runtime's original admitted request.
    /// A foreign or interrupted phase returns the same cleanup without effects.
    pub fn retry_in_advancement(
        self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReceipt,
        WorthQueryApplicationProductBranchCleanupFailure,
    > {
        let mut retirements = OwnerCleanupRetirements::default();
        let execution = match self.product.execution_for(phase) {
            Ok(execution) => execution,
            Err(denial) => {
                return Err(
                    self.failed(WorthQueryApplicationProductBranchCleanupDenial::Product(
                        WorthQueryProductBranchOwnerCleanupDenial::Execution(denial),
                    )),
                );
            }
        };
        self.retry_with_retirements(&execution, &mut retirements)
    }

    pub(crate) fn retry_with_retirements(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReceipt,
        WorthQueryApplicationProductBranchCleanupFailure,
    > {
        self.retry_admitted(execution, retirements)
            .map_err(|denial| self.failed(denial))
    }

    fn retry_admitted(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<
        WorthQueryProductBranchOwnerCleanupReceipt,
        WorthQueryApplicationProductBranchCleanupDenial,
    > {
        use WorthQueryApplicationProductBranchCleanupDenial as Denial;
        let Self {
            product,
            conditional,
            obligations,
            release_conditionals,
        } = self;
        let retired = product.retired_application_occurrence();
        if let Some((history, occurrence)) = obligations.as_ref().zip(retired.as_ref()) {
            let branch_name = occurrence.branch().name().as_str();
            let lifecycle = occurrence.incarnation().ordinal();
            for position in history.active_output_demands_for_branch(branch_name, lifecycle) {
                if let Err(denial) = history.discharge_output_demand(execution, position) {
                    return Err(Denial::ObligationDischarge(denial));
                }
            }
            for commit in history.active_output_sources_for_branch(branch_name, lifecycle) {
                if let Err(denial) = history.discharge_output_source(execution, commit) {
                    return Err(Denial::ObligationDischarge(denial));
                }
            }
        }
        if let Some(occurrence) = retired {
            release_conditionals
                .release_occurrence(execution, occurrence.incarnation(), conditional)
                .map_err(Denial::ConditionalRetirement)?;
        }
        if let Err(denial) = product.release_retired_history_with_request(execution, retirements) {
            return Err(Denial::Product(denial));
        }
        if let ConditionalOwner::Memory(owner) = conditional {
            let bases = product
                .pending_signal_bases()
                .map_err(Denial::SignalBasisObservation)?;
            let mut owner = owner
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for basis in bases {
                owner
                    .retire_owned_conditionals_on_signal_branch(&basis)
                    .map_err(Denial::ConditionalRetirement)?;
            }
        }
        product
            .retry_admitted(execution, retirements)
            .map_err(Denial::Product)
    }

    fn failed(
        self,
        denial: WorthQueryApplicationProductBranchCleanupDenial,
    ) -> WorthQueryApplicationProductBranchCleanupFailure {
        WorthQueryApplicationProductBranchCleanupFailure {
            denial,
            cleanup: self,
        }
    }
}

#[derive(Debug)]
pub struct WorthQueryApplicationProductBranchCleanupFailure {
    denial: WorthQueryApplicationProductBranchCleanupDenial,
    cleanup: WorthQueryApplicationProductBranchCleanup,
}

impl WorthQueryApplicationProductBranchCleanupFailure {
    pub const fn denial(&self) -> &WorthQueryApplicationProductBranchCleanupDenial {
        &self.denial
    }

    pub fn into_cleanup(self) -> WorthQueryApplicationProductBranchCleanup {
        self.cleanup
    }
}
