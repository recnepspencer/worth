//! An exact selected source remains live with its newly created candidate.
use super::*;
use crate::basis::{
    WorthQueryProductBranchAdmissionDenial, WorthQueryProductBranchAdmissionRefusalKind,
    WorthQueryProductBranchCreateError, WorthQueryProductBranchLease,
    WorthQueryProductBranchReadIdentity,
};
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchCloseReceipt;
use worth_query_declaration::facade::branch::WorthQueryProductBranchOwners;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_runtime_bridge::facade::BridgePreviewSessionHandle;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryApplicationProductBranchCloseDenial, WorthQuerySelectedProductOperation,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

mod adoption;
mod continuation;
mod fast_forward;
pub use adoption::{
    WorthQueryExpectedProductBranchAdoptionDenial, WorthQueryExpectedProductBranchAdoptionFailure,
};
pub use continuation::WorthQueryExpectedProductBranchCreationContinuation;
pub use fast_forward::{fast_forward_product_root, WorthQueryRootFastForwardDenial};

#[must_use = "configure and create the expected-source fork, or drop its admission"]
pub struct WorthQueryExpectedProductBranchFork<'runtime, Schema> {
    application: &'runtime WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    fork: WorthQueryProductBranchFork<'runtime>,
}

/// A candidate together with the actual source admission from which it was forked.
/// The branch selector permits ordinary candidate requests; it does not certify
/// adoption as an application model's head.
#[must_use = "retain the expected-source continuation or explicitly close the candidate"]
pub struct WorthQueryExpectedProductBranch<'runtime, Schema> {
    application: &'runtime WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: WorthQueryProductBranch,
    source: WorthQueryProductBranchLease,
    cleanup_pending: bool,
}

/// A candidate whose owner holds the runtime itself across calls instead of
/// borrowing it. It resumes only on the runtime that created it.
#[must_use = "resume the detached candidate to adopt or close it"]
pub struct WorthQueryDetachedExpectedProductBranch {
    runtime: u64,
    branch: WorthQueryProductBranch,
    source: WorthQueryProductBranchLease,
    cleanup_pending: bool,
}

/// A failed close retains both the candidate and its exact source continuation.
pub struct WorthQueryExpectedProductBranchCloseFailure<'runtime, Schema> {
    candidate: WorthQueryExpectedProductBranch<'runtime, Schema>,
    denial: WorthQueryApplicationProductBranchCloseDenial,
}

impl<'runtime, Schema: ApplicationSchema> WorthQueryApplicationProductBranches<'runtime, Schema> {
    /// Atomically reserves the next deterministic product branch ordinal and
    /// planned name so crash-recoverable journals can record intent before fork.
    pub fn reserve_planned_branch_ordinal(
        &self,
    ) -> Result<
        (u64, String),
        crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchCreationDenial,
    >{
        self.branches.reserve_planned_branch_ordinal()
    }

    /// Consume an admitted selection without selecting a newer source at creation.
    pub fn fork_expected(
        self,
        selected: WorthQuerySelectedProductOperation<'runtime, Schema>,
    ) -> Result<
        WorthQueryExpectedProductBranchFork<'runtime, Schema>,
        WorthQueryProductBranchAdmissionDenial,
    > {
        if !std::ptr::eq(self.application, selected.application()) {
            return Err(WorthQueryProductBranchAdmissionDenial::Refused(
                WorthQueryProductBranchAdmissionRefusalKind::ForeignOwner,
            ));
        }
        let (_, source, _) = selected.into_parts();
        Ok(WorthQueryExpectedProductBranchFork {
            application: self.application,
            fork: self
                .branches
                .fork_expected(source)
                .with_application_lifecycle(
                    std::sync::Arc::new(
                        crate::domain_computation::runtime_ports::OutputLineageForkAdapter::new(
                            self.application
                                .inner
                                .runtime
                                .primary_provider_ref()
                                .graph_ref()
                                .output_lineage_ref(),
                        ),
                    ),
                    self.application
                        .inner
                        .runtime
                        .primary_provider_ref()
                        .as_ref(),
                    self.application,
                ),
        })
    }
}

impl<'runtime, Schema: ApplicationSchema> WorthQueryExpectedProductBranchFork<'runtime, Schema> {
    pub fn components(
        mut self,
        choose: impl FnOnce(WorthQueryProductBranchOwners) -> WorthQueryProductBranchOwners,
    ) -> Self {
        self.fork = self.fork.components(choose);
        self
    }

    pub fn with_reserved_ordinal(mut self, ordinal: u64) -> Self {
        self.fork = self.fork.with_reserved_ordinal(ordinal);
        self
    }

    /// Name the candidate as a workspace gesture.
    pub fn as_workspace_gesture(
        mut self,
        name: crate::basis::WorthQueryWorkspaceGestureFork,
    ) -> Self {
        self.fork = self.fork.as_workspace_gesture(name);
        self
    }

    pub fn create(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<WorthQueryExpectedProductBranch<'runtime, Schema>, WorthQueryProductBranchCreateError>
    {
        let (branch, source) = self.fork.create_retaining_source(phase)?;
        Ok(WorthQueryExpectedProductBranch {
            application: self.application,
            branch,
            source,
            cleanup_pending: false,
        })
    }
}

impl<'runtime, Schema: ApplicationSchema> WorthQueryExpectedProductBranch<'runtime, Schema> {
    pub fn branch(&self) -> WorthQueryProductBranch {
        self.branch
    }

    /// Release the runtime borrow while the caller keeps the runtime alive.
    pub fn detach(self) -> WorthQueryDetachedExpectedProductBranch {
        WorthQueryDetachedExpectedProductBranch {
            runtime: self.application.commit_pulse().incarnation(),
            branch: self.branch,
            source: self.source,
            cleanup_pending: self.cleanup_pending,
        }
    }

    #[doc(hidden)]
    pub fn belongs_to(
        &self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> bool {
        std::ptr::eq(self.application, application)
    }

    /// Descriptive comparison data; the live source admission stays in this owner.
    pub fn expected_source(&self) -> WorthQueryProductBranchReadIdentity {
        WorthQueryProductBranchReadIdentity::from_observation(self.source.observation())
    }

    /// Portable description issued from the exact original World observation.
    pub fn source_product_reference(
        &self,
    ) -> Result<
        Option<worth_foundational::facade::DurableProductBranchReference>,
        worth_runtime_world::facade::WorldDurableMediumDenial,
    > {
        self.source.observation().durable_product_reference()
    }

    pub(in crate::domain_computation::primary_graph) fn application(
        &self,
    ) -> &WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        self.application
    }

    pub fn close(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<
        WorthQueryProductBranchCloseReceipt,
        WorthQueryExpectedProductBranchCloseFailure<'runtime, Schema>,
    > {
        let mut candidate = self;
        candidate
            .close_with_preview(phase, None)
            .map_err(|denial| WorthQueryExpectedProductBranchCloseFailure { candidate, denial })
    }

    /// Release the preview's snapshot pin after product retirement has begun.
    #[doc(hidden)]
    pub fn close_with_preview(
        &mut self,
        phase: &WorthQueryAdvancementPhase<'_>,
        preview: Option<&mut BridgePreviewSessionHandle>,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryApplicationProductBranchCloseDenial>
    {
        let entry = self.application.on_branch(self.branch);
        let closed = if self.cleanup_pending {
            entry.resume_close(phase)
        } else {
            entry.close_releasing(phase, None, || {
                if let Some(bridge) = preview {
                    bridge.release_retained_source();
                }
            })
        };
        self.cleanup_pending |= matches!(
            closed,
            Err(WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending(_))
        );
        closed
    }
}

impl WorthQueryDetachedExpectedProductBranch {
    pub fn branch(&self) -> WorthQueryProductBranch {
        self.branch
    }

    /// Borrow `application` again; refuses a runtime that did not create it.
    pub fn resume<Schema: ApplicationSchema>(
        self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<WorthQueryExpectedProductBranch<'_, Schema>, Self> {
        if application.commit_pulse().incarnation() != self.runtime {
            return Err(self);
        }
        Ok(WorthQueryExpectedProductBranch {
            application,
            branch: self.branch,
            source: self.source,
            cleanup_pending: self.cleanup_pending,
        })
    }
}

impl<'runtime, Schema> WorthQueryExpectedProductBranchCloseFailure<'runtime, Schema> {
    pub fn denial(&self) -> &WorthQueryApplicationProductBranchCloseDenial {
        &self.denial
    }

    pub fn into_parts(
        self,
    ) -> (
        WorthQueryExpectedProductBranch<'runtime, Schema>,
        WorthQueryApplicationProductBranchCloseDenial,
    ) {
        (self.candidate, self.denial)
    }
}

impl<Schema> std::fmt::Debug for WorthQueryExpectedProductBranchCloseFailure<'_, Schema> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryExpectedProductBranchCloseFailure")
            .field("branch", &self.candidate.branch)
            .field("denial", &self.denial)
            .finish()
    }
}
