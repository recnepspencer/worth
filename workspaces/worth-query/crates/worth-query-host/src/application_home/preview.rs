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

mod adoption;
pub(crate) use adoption::{PreviewAdoption, SettledPreview};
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
    named_gesture: bool,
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
            named_gesture: false,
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
        let graph = home.graph_runtime();
        if !self.expected.belongs_to(graph) {
            return Err(self.foreign_discard());
        }
        let mut preview = self;
        let scope = fresh_preview_scope(graph.runtime_clock().admission_clock());
        let result = graph.with_application_completion(&scope, |phase| {
            preview
                .expected
                .close_with_preview(&phase, preview.handle.get_mut())
        });
        result
            .map_err(WorthQueryPreviewDiscardDenial::Advancement)
            .and_then(|closed| {
                home.owned
                    .finish_branch_close(preview.selected_branch(), closed)
                    .map_err(WorthQueryPreviewDiscardDenial::Close)
            })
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
        let (expected, named_gesture) = creation::fork_expected_from_branch(
            self,
            branch,
            scope,
            lease,
            None,
            mode,
            Some(WorthQueryWorkspaceGestureFork),
            admit,
        )?;
        let mut preview = WorthQueryPreviewFork::new(label, mode, expected);
        preview.named_gesture = named_gesture;
        Ok(preview)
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
