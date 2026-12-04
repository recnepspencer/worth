//! Explicit disposal of caller read custody, never completion of a source mutation.
use super::denial;
use super::WorthQueryOutputDemandDenial;
use crate::ports::WorthQueryReadCleanupRuntime;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

/// Why a read request's native cleanup or recovery custody remains undisposed.
#[derive(Debug)]
pub enum WorthQueryOutputReadCloseDenial {
    Execution(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial),
    ForeignDemand,
    NativePublicationRetained,
    ProducerRecoveryRetained,
    Recovery(worth_query_execution_runtime::facade::WorthQueryProductUnpublishedRecoveryReleaseDenial),
    Owner(
        crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchOwnerCleanupDenial,
    ),
    Cleanup(WorthQueryOutputDemandDenial),
}

/// The original native cleanup owner transferred by a program producer refusal.
/// Physical cleanup and its original business outcome remain paired on every retry.
#[derive(Debug)]
#[must_use = "native producer cleanup and recovery must remain owned until discharged"]
pub struct WorthQueryOutputReadCleanup {
    pub(crate) custody: denial::cleanup_custody::DemandCleanupCustody,
}

impl WorthQueryOutputReadCleanup {
    pub(crate) fn from_custody(custody: denial::cleanup_custody::DemandCleanupCustody) -> Self {
        Self { custody }
    }

    pub fn producer_outcome(
        &mut self,
    ) -> Option<&crate::domain_computation::primary_graph::WorthQueryApplicationCommitOutcome> {
        self.custody.outcome()
    }

    pub fn close_in_advancement<R: WorthQueryReadCleanupRuntime>(
        &mut self,
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &R,
    ) -> Result<(), WorthQueryOutputReadCloseDenial> {
        self.custody.close_read(phase, &mut |recovery| {
            runtime.close_product_publication_recovery_in_advancement(phase, recovery)
        })
    }

    pub fn retired_component_count(&mut self) -> usize {
        self.custody.retired_components()
    }

    pub fn receipt_mut(
        &mut self,
    ) -> Option<
        &mut crate::domain_computation::primary_graph::WorthQueryApplicationManagedCleanupReceipt,
    > {
        self.custody.receipt_mut()
    }

    pub fn receipt(
        &mut self,
    ) -> Option<&crate::domain_computation::primary_graph::WorthQueryApplicationManagedCleanupReceipt>
    {
        self.custody.receipt()
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryOutputReadCloseDenial, "query.output_read.close", "The output read could not close.",
    match {
        Self::Execution(cause) => (from cause),
        Self::Cleanup(cause) => (from cause),
        Self::ForeignDemand => (Authorization),
        Self::NativePublicationRetained | Self::ProducerRecoveryRetained | Self::Recovery(_) | Self::Owner(_) => (Unavailable),
    }
);
