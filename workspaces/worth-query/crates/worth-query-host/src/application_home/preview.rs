//! Expected-source preview forks ("what-if" branches) with atomic adoption,
//! custody-preserving continuation recovery, and active-branch close protection.
use std::sync::OnceLock;
use std::time::Duration;
use worth_runtime_bridge::facade::BridgePreviewSessionHandle;

use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::product::{
    WorthQueryExpectedProductBranch, WorthQueryProductBranch, WorthQueryProductBranchCloseReceipt,
    WorthQueryProductBranchCreationRecovery, WorthQueryProductBranchReadIdentity,
    WorthQueryWorkspaceGestureFork,
};

use super::WorthQueryApplicationHome;
use crate::session::workspace::SessionWorkspaceDenial;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase;

mod creation;
mod denials;
mod detached;
use creation::{continue_expected_recovery, fork_expected_from_active_with_scope};
pub(crate) use detached::DetachedPreviewFork;
mod mode;
pub use denials::{
    WorthQueryPreviewAdoptDenial, WorthQueryPreviewAdoptFailure, WorthQueryPreviewDiscardDenial,
    WorthQueryPreviewDiscardFailure, WorthQueryPreviewForkDenial,
};
pub use mode::PreviewMode;

/// A preview of the Home's exact active head, with explicit component ownership.
/// Settle the preview by adopting or discarding it.
#[must_use = "adopt or discard the preview fork before closing the Home"]
pub struct WorthQueryPreviewFork<'home, Schema: ApplicationSchema> {
    label: String,
    mode: PreviewMode,
    handle: OnceLock<BridgePreviewSessionHandle>,
    expected: WorthQueryExpectedProductBranch<'home, Schema>,
}

impl<'home, Schema: ApplicationSchema> WorthQueryPreviewFork<'home, Schema> {
    /// Human-readable label attached to this preview fork.
    pub fn label(&self) -> &str {
        &self.label
    }

    fn new(
        label: String,
        mode: PreviewMode,
        expected: WorthQueryExpectedProductBranch<'home, Schema>,
    ) -> Self {
        Self {
            label,
            mode,
            handle: OnceLock::new(),
            expected,
        }
    }

    pub fn mode(&self) -> PreviewMode {
        self.mode
    }

    /// The mutation branch is available for modes with isolated Relational truth.
    pub fn branch(&self) -> Option<WorthQueryProductBranch> {
        self.mode.forks_relational().then(|| self.selected_branch())
    }

    pub(crate) fn selected_branch(&self) -> WorthQueryProductBranch {
        self.expected.branch()
    }

    pub(crate) fn belongs_to(
        &self,
        graph: &worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> bool {
        self.expected.belongs_to(graph)
    }

    /// Binds the preview session to its selected component pair on first use.
    pub fn bridge_handle<Program>(
        &self,
        home: &WorthQueryApplicationHome<Schema, Program>,
    ) -> Result<&BridgePreviewSessionHandle, WorthQueryPreviewForkDenial> {
        self.bridge_handle_on(home.graph_runtime())
    }

    pub(crate) fn bridge_handle_on(
        &self,
        graph: &worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<&BridgePreviewSessionHandle, WorthQueryPreviewForkDenial> {
        if !self.expected.belongs_to(graph) {
            return Err(WorthQueryPreviewForkDenial::ForeignHome);
        }
        bind_bridge_handle(&self.handle, graph, self.selected_branch(), &self.label)
    }

    /// Descriptive identity of the exact source head this preview was forked from.
    pub fn expected_source(&self) -> WorthQueryProductBranchReadIdentity {
        self.expected.expected_source()
    }

    pub(crate) fn source_product_reference(
        &self,
    ) -> Result<
        Option<worth_foundational::facade::DurableProductBranchReference>,
        worth_runtime_world::facade::WorldDurableMediumDenial,
    > {
        self.expected.source_product_reference()
    }

    /// Discards this preview fork cleanly without modifying the Home's active head.
    pub fn discard<Program>(
        self,
        home: &'home WorthQueryApplicationHome<Schema, Program>,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryPreviewDiscardFailure<'home, Schema>>
    {
        if !self.expected.belongs_to(home.graph_runtime()) {
            return Err(WorthQueryPreviewDiscardFailure {
                preview: self,
                denial: WorthQueryPreviewDiscardDenial::ForeignHome,
            });
        }
        let mut preview = self;
        let scope = fresh_preview_scope(home.graph_runtime().runtime_clock().admission_clock());
        let result = home
            .graph_runtime()
            .with_application_completion(&scope, |phase| {
                preview
                    .expected
                    .close_with_preview(&phase, preview.handle.get_mut())
            });
        result
            .map_err(WorthQueryPreviewDiscardDenial::Advancement)
            .and_then(|closed| closed.map_err(WorthQueryPreviewDiscardDenial::Close))
            .map_err(|denial| WorthQueryPreviewDiscardFailure { preview, denial })
    }
}

/// Binds `branch`'s preview session into `slot` on first use.
fn bind_bridge_handle<'slot, Schema: ApplicationSchema>(
    slot: &'slot OnceLock<BridgePreviewSessionHandle>,
    graph: &worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<
        Schema,
    >,
    branch: WorthQueryProductBranch,
    label: &str,
) -> Result<&'slot BridgePreviewSessionHandle, WorthQueryPreviewForkDenial> {
    if let Some(handle) = slot.get() {
        return Ok(handle);
    }
    let handle = graph
        .with_application_completion(
            &fresh_preview_scope(graph.runtime_clock().admission_clock()),
            |phase| graph.bind_branch_preview(&phase, branch, label),
        )
        .map_err(WorthQueryPreviewForkDenial::Advancement)?
        .map_err(WorthQueryPreviewForkDenial::Selection)?;
    Ok(slot.get_or_init(|| handle))
}

pub(crate) fn fresh_preview_scope(clock: &WorthQueryAdmissionClock) -> WorthQueryRequestScope {
    WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    )
}

fn preview_creation_scope(clock: &WorthQueryAdmissionClock) -> WorthQueryRequestScope {
    with_default_preview_deadline(fresh_preview_scope(clock))
}

pub(crate) fn with_default_preview_deadline(
    scope: WorthQueryRequestScope,
) -> WorthQueryRequestScope {
    const DEFAULT_PREVIEW_CREATION_LIMIT: Duration = Duration::from_secs(15);
    if scope.deadline().is_some() {
        return scope;
    }
    WorthQueryRequestScope::new(
        Some(scope.clock().now() + DEFAULT_PREVIEW_CREATION_LIMIT),
        scope.cancellation().clone(),
        scope.clock().clone(),
    )
}

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Forks a new preview branch from the Home's exact current active head.
    /// A busy publication can complete within the default Home request deadline.
    pub fn fork_preview(
        &self,
        label: impl Into<String>,
        mode: PreviewMode,
    ) -> Result<WorthQueryPreviewFork<'_, Schema>, WorthQueryPreviewForkDenial> {
        let scope = preview_creation_scope(self.graph_runtime().runtime_clock().admission_clock());
        self.fork_preview_with_scope(label, mode, &scope)
    }

    /// Forks a new preview branch under an explicit [`WorthQueryRequestScope`].
    /// A timed scope can wait for busy publication until cancellation or its deadline.
    /// An untimed scope returns busy publication custody for a later attempt.
    pub fn fork_preview_with_scope(
        &self,
        label: impl Into<String>,
        mode: PreviewMode,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryPreviewFork<'_, Schema>, WorthQueryPreviewForkDenial> {
        if self.is_directory() && mode.forks_signal() {
            return Err(
                WorthQueryPreviewForkDenial::DurableSignalRetirementRequired { recovery: None },
            );
        }
        let label = label.into();
        let expected = fork_expected_from_active_with_scope(self, scope, None, mode)?;
        Ok(WorthQueryPreviewFork::new(label, mode, expected))
    }

    /// Fork a gesture from `branch`'s exact current head.
    pub(crate) fn fork_workspace_gesture(
        &self,
        label: String,
        branch: WorthQueryProductBranch,
        scope: &WorthQueryRequestScope,
        lease: &worth_execution::ExecutionResourceLease,
        admit: impl FnOnce(&WorthQueryAdvancementPhase<'_>) -> Result<(), SessionWorkspaceDenial>,
    ) -> Result<WorthQueryPreviewFork<'_, Schema>, SessionWorkspaceDenial> {
        let mode = PreviewMode::RelationalOnly;
        let expected = creation::fork_expected_from_branch(
            self,
            branch,
            scope,
            lease,
            None,
            mode,
            Some(WorthQueryWorkspaceGestureFork),
            admit,
        )?;
        Ok(WorthQueryPreviewFork::new(label, mode, expected))
    }

    pub(super) fn fork_preview_with_reserved_ordinal(
        &self,
        label: impl Into<String>,
        ordinal: u64,
    ) -> Result<WorthQueryPreviewFork<'_, Schema>, WorthQueryPreviewForkDenial> {
        let scope = preview_creation_scope(self.graph_runtime().runtime_clock().admission_clock());
        let label = label.into();
        let mode = PreviewMode::RelationalOnly;
        let expected = fork_expected_from_active_with_scope(self, &scope, Some(ordinal), mode)?;
        Ok(WorthQueryPreviewFork::new(label, mode, expected))
    }

    /// Continues an unpublished preview creation recovery under `scope`,
    /// preserving exact recovery custody if pre-entry admission refuses.
    pub fn continue_preview_recovery(
        &self,
        label: impl Into<String>,
        mode: PreviewMode,
        recovery: WorthQueryProductBranchCreationRecovery,
        scope: &WorthQueryRequestScope,
    ) -> Result<WorthQueryPreviewFork<'_, Schema>, WorthQueryPreviewForkDenial> {
        if recovery.expected_components() != Some(mode.components()) {
            return Err(WorthQueryPreviewForkDenial::RecoveryMode(recovery));
        }
        if self.is_directory() && mode.forks_signal() {
            return Err(
                WorthQueryPreviewForkDenial::DurableSignalRetirementRequired {
                    recovery: Some(recovery),
                },
            );
        }
        let label = label.into();
        let expected = continue_expected_recovery(self, recovery, scope)?;
        Ok(WorthQueryPreviewFork::new(label, mode, expected))
    }

    /// Atomically adopts a preview fork as the World's root if
    /// and only if the source head has not moved since the preview was forked.
    ///
    /// On success returns the previous active branch; subsequent
    /// [`Self::session`] calls target the adopted branch. Reopening a Directory
    /// Home starts on the acknowledged adopted branch. On refusal returns the
    /// preview fork intact alongside the exact adoption denial (check
    /// [`WorthQueryPreviewAdoptDenial::is_stale_head`]).
    pub fn adopt_preview<'home>(
        &'home self,
        preview: WorthQueryPreviewFork<'home, Schema>,
    ) -> Result<WorthQueryProductBranch, WorthQueryPreviewAdoptFailure<'home, Schema>> {
        let scope = fresh_preview_scope(self.graph_runtime().runtime_clock().admission_clock());
        self.adopt_preview_with_head(
            preview,
            &scope,
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            |_| Ok(()),
            "adopt_preview",
        )
        .map(|(previous, _)| previous)
    }

    pub(crate) fn adopt_preview_with_head<'home>(
        &'home self,
        preview: WorthQueryPreviewFork<'home, Schema>,
        scope: &WorthQueryRequestScope,
        funding: worth_execution::ExecutionAllocationPolicy<'_, '_>,
        admit: impl FnOnce(&WorthQueryAdvancementPhase<'_>) -> Result<(), SessionWorkspaceDenial>,
        operation: &str,
    ) -> Result<
        (
            WorthQueryProductBranch,
            worth_runtime_world::facade::CompositeCommitIdentity,
        ),
        WorthQueryPreviewAdoptFailure<'home, Schema>,
    > {
        if preview.mode == PreviewMode::ReadOverlay {
            return Err(WorthQueryPreviewAdoptFailure {
                preview,
                denial: WorthQueryPreviewAdoptDenial::ReadOverlay,
            });
        }
        let source = preview.expected_source().lifecycle_incarnation().ordinal();
        let observed_tip = self
            .environments
            .branch_custody()
            .redo_tip(source)
            .ok()
            .flatten();
        let graph = self.graph_runtime();
        let result = graph.with_funded_application_completion(scope, funding, |phase| {
            let _root_change = self.lock_root_change();
            admit(&phase).map_err(WorthQueryPreviewAdoptDenial::Authorization)?;
            let adopted = preview
                .expected
                .adopt_product_root(&phase, Some(preview.label()));
            if let Some(head) = adopted.adopted_head() {
                if let (Some(tip), Ok(execution)) = (
                    observed_tip,
                    phase.checked_execution_request_for(graph.product_runtime()),
                ) {
                    let _ = self
                        .environments
                        .branch_custody()
                        .release_observed_redo_tip(&execution, source, tip);
                }
                if self.transaction_taps.is_active() {
                    use super::diagnostics::{SettledHead, TransactionKind, WorkLedgerSummary};
                    Self::record_head_transition(
                        &self.transaction_taps,
                        graph,
                        TransactionKind::BranchOperation,
                        operation,
                        SettledHead::Reference(head),
                        WorkLedgerSummary::default(),
                    );
                }
            }
            adopted
                .into_outcome()
                .map_err(WorthQueryPreviewAdoptDenial::Adoption)
        });
        result
            .map_err(WorthQueryPreviewAdoptDenial::Advancement)
            .and_then(|adopted| adopted)
            .map_err(|denial| WorthQueryPreviewAdoptFailure { preview, denial })
    }

    /// Closes a previously replaced branch (such as the branch returned by
    /// [`Self::adopt_preview`]) cleanly under application completion.
    ///
    /// Refuses with [`WorthQueryPreviewDiscardDenial::ActiveBranchProtected`]
    /// if `branch` is currently this Home's active head, coordinated atomically
    /// with [`Self::adopt_preview`].
    pub fn close_branch(
        &self,
        branch: WorthQueryProductBranch,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryPreviewDiscardDenial> {
        let scope = fresh_preview_scope(self.graph_runtime().runtime_clock().admission_clock());
        self.graph_runtime()
            .with_application_completion(&scope, |phase| {
                let _root_change = self
                    .root_change
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if self.active_branch() == branch {
                    return Err(WorthQueryPreviewDiscardDenial::ActiveBranchProtected);
                }
                let outcome = self.graph_runtime().on_branch(branch).close(&phase);
                drop(_root_change);
                self.owned
                    .finish_branch_close(branch, outcome)
                    .map_err(WorthQueryPreviewDiscardDenial::Close)
            })
            .map_err(WorthQueryPreviewDiscardDenial::Advancement)?
    }
}
