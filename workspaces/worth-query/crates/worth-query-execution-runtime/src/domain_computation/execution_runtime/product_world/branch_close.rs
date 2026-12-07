//! Exact Product World branch retirement with bounded Query cleanup custody.

use worth_runtime_world::facade::{RuntimeWorldBranchRetirementDenial, RuntimeWorldServiceDenial};

use super::{
    WorthQueryProductBranchOwnerCleanup, WorthQueryProductBranchOwnerCleanupFailure,
    WorthQueryProductRuntime, WorthQueryRetiredProductOccurrence,
};
use crate::basis::{WorthQueryProductBranch, WorthQueryProductBranchAdmissionDenial};

#[derive(Debug)]
pub enum WorthQueryProductBranchCloseDenial {
    Selection(WorthQueryProductBranchAdmissionDenial),
    Request(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial),
    OwnerUnavailable,
    AlreadyClosed,
    CapacityExhausted,
    CleanupCapacityExhausted,
    /// The branch's protection forbids ending it.
    Protection(worth_runtime_world::facade::BranchProtectionDenial),
    OwnerCleanupPending(WorthQueryProductBranchOwnerCleanupFailure),
    /// The Home's installed cross-branch admission refused the close.
    CrossBranchRefused,
}

#[derive(Debug)]
pub struct WorthQueryProductBranchCloseReceipt {
    branch: WorthQueryProductBranch,
    retired_component_count: usize,
}

impl WorthQueryProductBranchCloseReceipt {
    pub(crate) fn from_owner_cleanup(
        branch: WorthQueryProductBranch,
        cleanup: super::WorthQueryProductBranchOwnerCleanupReceipt,
    ) -> Self {
        Self {
            branch,
            retired_component_count: cleanup.retired_component_count(),
        }
    }

    pub const fn product_branch(&self) -> WorthQueryProductBranch {
        self.branch
    }

    pub const fn retired_component_count(&self) -> usize {
        self.retired_component_count
    }

    pub const fn is_complete(&self) -> bool {
        true
    }
}

pub enum WorthQueryProductBranchCloseScope {
    Workspace,
    Application,
}

pub struct WorthQueryPendingProductBranchClose {
    runtime: WorthQueryProductRuntime,
    branch: WorthQueryProductBranch,
    occurrence: WorthQueryRetiredProductOccurrence,
    cleanup_identity: u64,
}

impl WorthQueryPendingProductBranchClose {
    pub const fn occurrence(&self) -> &WorthQueryRetiredProductOccurrence {
        &self.occurrence
    }

    pub fn into_cleanup(self) -> (WorthQueryProductBranch, WorthQueryProductBranchOwnerCleanup) {
        (
            self.branch,
            WorthQueryProductBranchOwnerCleanup::new(self.runtime, self.cleanup_identity),
        )
    }

    pub fn finish(
        self,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryProductBranchCloseDenial> {
        let (branch, cleanup) = self.into_cleanup();
        cleanup
            .retry()
            .map(|receipt| WorthQueryProductBranchCloseReceipt::from_owner_cleanup(branch, receipt))
            .map_err(WorthQueryProductBranchCloseDenial::OwnerCleanupPending)
    }
}

impl WorthQueryProductRuntime {
    pub(crate) fn begin_product_branch_close(
        &self,
        branch: WorthQueryProductBranch,
        scope: WorthQueryProductBranchCloseScope,
    ) -> Result<WorthQueryPendingProductBranchClose, WorthQueryProductBranchCloseDenial> {
        use WorthQueryProductBranchCloseDenial::Request;
        self.with_advancement(|phase| {
            let execution = phase.checked_execution_request_for(self).map_err(Request)?;
            self.begin_product_branch_close_with_request(branch, scope, &execution, None)
        })
        .map_err(Request)?
    }

    pub(crate) fn begin_product_branch_close_with_request(
        &self,
        branch: WorthQueryProductBranch,
        scope: WorthQueryProductBranchCloseScope,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        admitted: Option<&worth_proof::AdmittedReferenceMove>,
    ) -> Result<WorthQueryPendingProductBranchClose, WorthQueryProductBranchCloseDenial> {
        let observed = self
            .admit_product_occurrence(branch.occurrence())
            .map_err(WorthQueryProductBranchCloseDenial::Selection)?;
        let occurrence = WorthQueryRetiredProductOccurrence::new(
            observed.branch_identity().clone(),
            observed.observation().lifecycle_incarnation(),
        );
        let cleanup = match scope {
            WorthQueryProductBranchCloseScope::Workspace => {
                self.reserve_owner_cleanup_for_workspace_retirement()
            }
            WorthQueryProductBranchCloseScope::Application => {
                self.reserve_owner_cleanup_for_application_retirement(occurrence.clone())
            }
        }
        .map_err(|_| WorthQueryProductBranchCloseDenial::CleanupCapacityExhausted)?;
        let report = self
            .retire_product_branch_with_request(&observed, execution, admitted)
            .map_err(map_retirement_denial)?;
        drop(observed);
        Ok(WorthQueryPendingProductBranchClose {
            runtime: self.clone(),
            branch,
            occurrence,
            cleanup_identity: cleanup.install_retirement(report),
        })
    }
}

fn map_retirement_denial(
    denial: RuntimeWorldServiceDenial<RuntimeWorldBranchRetirementDenial>,
) -> WorthQueryProductBranchCloseDenial {
    match denial {
        RuntimeWorldServiceDenial::Denied(RuntimeWorldBranchRetirementDenial::StaleIncarnation) => {
            WorthQueryProductBranchCloseDenial::Selection(
                crate::basis::WorthQueryProductBranchAdmissionDenial::Refused(
                    crate::basis::WorthQueryProductBranchAdmissionRefusalKind::StaleIncarnation,
                ),
            )
        }
        RuntimeWorldServiceDenial::OwnerUnavailable(_)
        | RuntimeWorldServiceDenial::Denied(
            RuntimeWorldBranchRetirementDenial::OwnerUnavailable
            | RuntimeWorldBranchRetirementDenial::PendingRequest(_),
        ) => {
            WorthQueryProductBranchCloseDenial::OwnerUnavailable
        }
        RuntimeWorldServiceDenial::Denied(RuntimeWorldBranchRetirementDenial::AlreadyRetired) => {
            WorthQueryProductBranchCloseDenial::AlreadyClosed
        }
        RuntimeWorldServiceDenial::Denied(RuntimeWorldBranchRetirementDenial::Protection(
            denial,
        )) => WorthQueryProductBranchCloseDenial::Protection(denial),
        RuntimeWorldServiceDenial::Denied(
            RuntimeWorldBranchRetirementDenial::CapacityExhausted,
        ) => WorthQueryProductBranchCloseDenial::CapacityExhausted,
        RuntimeWorldServiceDenial::Denied(
            RuntimeWorldBranchRetirementDenial::CrossBranchRefused,
        ) => WorthQueryProductBranchCloseDenial::CrossBranchRefused,
        RuntimeWorldServiceDenial::Denied(RuntimeWorldBranchRetirementDenial::Request(denial)) => {
            WorthQueryProductBranchCloseDenial::Request(
                crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::advancement_denial(denial),
            )
        }
    }
}

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryProductBranchCloseDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Selection(cause) => description!(
            "query.runtime.product_branch_close.selection",
            from cause,
            "Product branch close: selection.",
        ),
        Self::Request(cause) => description!(
            "query.runtime.product_branch_close.request",
            from cause,
            "Product branch close: request.",
        ),
        Self::OwnerUnavailable => description!(
            "query.runtime.product_branch_close.owner_unavailable",
            Unavailable,
            "Product branch close: owner unavailable.",
        ),
        Self::AlreadyClosed => description!(
            "query.runtime.product_branch_close.already_closed",
            Conflict,
            "Product branch close: already closed.",
        ),
        Self::CapacityExhausted => description!(
            "query.runtime.product_branch_close.capacity_exhausted",
            Exhausted,
            "Product branch close: capacity exhausted.",
        ),
        Self::CleanupCapacityExhausted => description!(
            "query.runtime.product_branch_close.cleanup_capacity_exhausted",
            Exhausted,
            "Product branch close: cleanup capacity exhausted.",
        ),
        Self::Protection(cause) => description!(
            "query.runtime.product_branch_close.protection",
            from cause,
            "The branch's protection forbids closing it.",
        ),
        Self::OwnerCleanupPending(cause) => description!(
            "query.runtime.product_branch_close.owner_cleanup_pending",
            from cause,
            "Product branch close: owner cleanup pending.",
        ),
        Self::CrossBranchRefused => description!(
            "query.runtime.product_branch_close.cross_branch_refused",
            Invariant,
            "Product branch close: the cross-branch admission refused it.",
        ),
    }
});

impl std::error::Error for WorthQueryProductBranchCloseDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Selection(cause) => Some(cause),
            Self::Request(cause) => Some(cause),
            Self::OwnerCleanupPending(cause) => Some(cause),
            Self::Protection(cause) => Some(cause),
            Self::OwnerUnavailable
            | Self::CrossBranchRefused
            | Self::AlreadyClosed
            | Self::CapacityExhausted
            | Self::CleanupCapacityExhausted => None,
        }
    }
}
