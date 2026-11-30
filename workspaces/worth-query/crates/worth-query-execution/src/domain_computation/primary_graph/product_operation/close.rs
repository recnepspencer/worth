//! Application-scoped close of one Query product occurrence.

use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchCloseReceiptInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchOwnerCleanupInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeOwnerCleanupInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;

use super::{
    WorthQueryApplicationProductBranchCleanup, WorthQueryApplicationProductBranchCleanupFailure,
    WorthQueryProductEntry,
};
use crate::domain_computation::execution_runtime::product_world::{
    OwnerCleanupRetirements, WorthQueryProductBranchCloseDenial,
    WorthQueryProductBranchCloseReceipt, WorthQueryProductBranchCloseScope,
};

/// Why closing a product branch from an application was refused or left
/// unfinished.
#[derive(Debug)]
pub enum WorthQueryApplicationProductBranchCloseDenial {
    ForeignPhase,
    /// The application's pending publication on the branch could not be
    /// settled first. The close did not begin.
    ApplicationSettlementPending,
    /// An inbound-capable dispatch still owns completion/recovery custody.
    OutstandingExternalEffect,
    /// The product runtime refused to begin the close. Nothing was closed.
    Product(WorthQueryProductBranchCloseDenial),
    /// The close began and the branch's retention was released, but owner
    /// cleanup did not finish. Retry the cleanup the failure carries; it is
    /// also listed by `pending_cleanup`.
    OwnerCleanupPending(WorthQueryApplicationProductBranchCleanupFailure),
}

impl<Schema: ApplicationSchema> WorthQueryProductEntry<'_, Schema> {
    pub(super) fn resume_close(
        self,
        phase: &crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryApplicationProductBranchCloseDenial>
    {
        let runtime = self.application.inner.runtime.product_runtime_ref();
        phase
            .execution_request_for(runtime)
            .map_err(|_| WorthQueryApplicationProductBranchCloseDenial::ForeignPhase)?;
        let cleanup = runtime
            .pending_owner_cleanup()
            .into_iter()
            .find(|cleanup| {
                cleanup
                    .retired_application_occurrence()
                    .is_some_and(|occurrence| occurrence.incarnation() == self.branch.occurrence())
            })
            .ok_or(WorthQueryApplicationProductBranchCloseDenial::Product(
                WorthQueryProductBranchCloseDenial::AlreadyClosed,
            ))?;
        WorthQueryApplicationProductBranchCleanup::new(
            cleanup,
            self.application
                .inner
                .runtime
                .bridge_ref()
                .conditional_operations(),
            self.application
                .installed_program_support()
                .map(|support| support.obligation_history()),
        )
        .retry_in_advancement(phase)
        .map(|receipt| {
            WorthQueryProductBranchCloseReceipt::from_owner_cleanup(self.branch, receipt)
        })
        .map_err(WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending)
    }

    pub fn close(
        self,
        phase: &crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryApplicationProductBranchCloseDenial>
    {
        self.close_releasing(phase, None, || {})
    }

    /// Close under the decision its authorization owner made for it.
    pub fn close_admitted(
        self,
        phase: &crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>,
        admitted: &worth_proof::AdmittedReferenceMove,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryApplicationProductBranchCloseDenial>
    {
        self.close_releasing(phase, Some(admitted), || {})
    }

    pub(super) fn close_releasing(
        self,
        phase: &crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>,
        admitted: Option<&worth_proof::AdmittedReferenceMove>,
        release_retired_pin: impl FnOnce(),
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryApplicationProductBranchCloseDenial>
    {
        let execution = phase
            .execution_request_for(self.application.inner.runtime.product_runtime_ref())
            .map_err(|_| WorthQueryApplicationProductBranchCloseDenial::ForeignPhase)?;
        let mut retirements = OwnerCleanupRetirements::default();
        let occurrence = self.branch.occurrence();
        let pending_correction = self
            .application
            .inner
            .runtime
            .primary_provider_ref()
            .inspect_pending_application_idempotency(occurrence)
            .flatten()
            .filter(|binding| binding.correction_identity().is_some());
        let command_lane = pending_correction.as_ref().and_then(|binding| {
            self.application
                .inner
                .runtime
                .primary_provider_ref()
                .correction_commit_lane(binding)
        });
        let _command = command_lane.as_ref().map(|lane| lane.enter());
        let commit_lane = self
            .application
            .inner
            .runtime
            .primary_provider_ref()
            .application_branch_commit_lane_for_occurrence(occurrence);
        let _coordination = commit_lane.enter();
        let current_correction = self
            .application
            .inner
            .runtime
            .primary_provider_ref()
            .inspect_pending_application_idempotency(occurrence)
            .flatten()
            .filter(|binding| binding.correction_identity().is_some());
        if current_correction != pending_correction {
            return Err(
                WorthQueryApplicationProductBranchCloseDenial::ApplicationSettlementPending,
            );
        }
        self.application
            .inner
            .runtime
            .primary_provider_ref()
            .settle_before_product_retirement(&execution, occurrence)
            .map_err(|_| {
                WorthQueryApplicationProductBranchCloseDenial::ApplicationSettlementPending
            })?;
        if self
            .application
            .inner
            .runtime
            .primary_provider_ref()
            .has_outstanding_dispatch_for_branch(occurrence)
        {
            return Err(WorthQueryApplicationProductBranchCloseDenial::OutstandingExternalEffect);
        }
        let pending = self
            .application
            .inner
            .runtime
            .product_runtime_ref()
            .begin_product_branch_close_with_request(
                self.branch,
                WorthQueryProductBranchCloseScope::Application,
                &execution,
                admitted,
            )
            .map_err(WorthQueryApplicationProductBranchCloseDenial::Product)?;
        release_retired_pin();
        self.application
            .inner
            .runtime
            .output_demands_ref()
            .release_product_occurrence(pending.occurrence().incarnation());
        self.application
            .inner
            .runtime
            .primary_provider_ref()
            .release_product_occurrence_retention(
                pending.occurrence().branch(),
                pending.occurrence().incarnation(),
            );
        let obligations = self.application.installed_program_support().map(|support| {
            let history = support.obligation_history();
            history.mark_branch_retired(
                pending.occurrence().branch().name().as_str(),
                pending.occurrence().incarnation().ordinal(),
            );
            history
        });
        let (branch, cleanup) = pending.into_cleanup();
        WorthQueryApplicationProductBranchCleanup::new(
            cleanup,
            self.application
                .inner
                .runtime
                .bridge_ref()
                .conditional_operations(),
            obligations,
        )
        .retry_with_retirements(&execution, &mut retirements)
        .map(|receipt| WorthQueryProductBranchCloseReceipt::from_owner_cleanup(branch, receipt))
        .map_err(WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending)
    }
}
