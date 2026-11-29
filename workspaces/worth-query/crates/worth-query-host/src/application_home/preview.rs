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
};

use super::WorthQueryApplicationHome;

mod creation;
mod denials;
use creation::{continue_expected_recovery, fork_expected_from_active_with_scope};
mod mode;
pub use mode::PreviewMode;
pub use denials::{
    WorthQueryPreviewAdoptDenial, WorthQueryPreviewAdoptFailure, WorthQueryPreviewDiscardDenial,
    WorthQueryPreviewDiscardFailure, WorthQueryPreviewForkDenial,
};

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
        self.bridge_handle_on(home.primary_graph())
    }

    pub(crate) fn bridge_handle_on(
        &self,
        graph: &worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<&BridgePreviewSessionHandle, WorthQueryPreviewForkDenial> {
        if !self.expected.belongs_to(graph) {
            return Err(WorthQueryPreviewForkDenial::ForeignHome);
        }
        if let Some(handle) = self.handle.get() {
            return Ok(handle);
        }
        let handle = graph
            .with_application_completion(
                &fresh_preview_scope(graph.runtime_clock().admission_clock()),
                |phase| graph.bind_branch_preview(&phase, self.selected_branch(), &self.label),
            )
            .map_err(WorthQueryPreviewForkDenial::Advancement)?
            .map_err(WorthQueryPreviewForkDenial::Selection)?;
        Ok(self.handle.get_or_init(|| handle))
    }

    /// Descriptive identity of the exact source head this preview was forked from.
    pub fn expected_source(&self) -> WorthQueryProductBranchReadIdentity {
        self.expected.expected_source()
    }

    /// Discards this preview fork cleanly without modifying the Home's active head.
    pub fn discard<Program>(
        self,
        home: &'home WorthQueryApplicationHome<Schema, Program>,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryPreviewDiscardFailure<'home, Schema>>
    {
        if !self.expected.belongs_to(home.primary_graph()) {
            return Err(WorthQueryPreviewDiscardFailure {
                preview: self,
                denial: WorthQueryPreviewDiscardDenial::ForeignHome,
            });
        }
        let Self {
            label,
            mode,
            mut handle,
            expected,
        } = self;
        let mut slot = Some(expected);
        let scope = fresh_preview_scope(home.primary_graph().runtime_clock().admission_clock());
        let result = home
            .primary_graph()
            .with_application_completion(&scope, |phase| {
                let candidate = slot.take().expect("advancement runs once");
                candidate.close_with_preview(&phase, handle.get_mut())
            },
        );
        match result {
            Ok(Ok(receipt)) => Ok(receipt),
            Ok(Err(failure)) => {
                let (candidate, denial) = failure.into_parts();
                Err(WorthQueryPreviewDiscardFailure {
                    preview: Self {
                        label,
                        mode,
                        handle,
                        expected: candidate,
                    },
                    denial: WorthQueryPreviewDiscardDenial::Close(denial),
                })
            }
            Err(denial) => Err(WorthQueryPreviewDiscardFailure {
                preview: Self {
                    label,
                    mode,
                    handle,
                    expected: slot.take().expect("failed advancement preserved preview"),
                },
                denial: WorthQueryPreviewDiscardDenial::Advancement(denial),
            }),
        }
    }
}

fn fresh_preview_scope(clock: &WorthQueryAdmissionClock) -> WorthQueryRequestScope {
    WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    )
}

fn preview_creation_scope(clock: &WorthQueryAdmissionClock) -> WorthQueryRequestScope {
    const DEFAULT_PREVIEW_CREATION_LIMIT: Duration = Duration::from_secs(15);
    WorthQueryRequestScope::new(
        Some(clock.now() + DEFAULT_PREVIEW_CREATION_LIMIT),
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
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
        let scope = preview_creation_scope(self.primary_graph().runtime_clock().admission_clock());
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
            return Err(WorthQueryPreviewForkDenial::DurableSignalRetirementRequired {
                recovery: None,
            });
        }
        let label = label.into();
        let expected = fork_expected_from_active_with_scope(self, scope, None, mode)?;
        Ok(WorthQueryPreviewFork::new(label, mode, expected))
    }

    pub(super) fn fork_preview_with_reserved_ordinal(
        &self,
        label: impl Into<String>,
        ordinal: u64,
    ) -> Result<WorthQueryPreviewFork<'_, Schema>, WorthQueryPreviewForkDenial> {
        let scope = preview_creation_scope(self.primary_graph().runtime_clock().admission_clock());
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
            return Err(WorthQueryPreviewForkDenial::DurableSignalRetirementRequired {
                recovery: Some(recovery),
            });
        }
        let label = label.into();
        let expected = continue_expected_recovery(self, recovery, scope)?;
        Ok(WorthQueryPreviewFork::new(label, mode, expected))
    }

    /// Atomically adopts a preview fork as this Home instance's active head if
    /// and only if the source head has not moved since the preview was forked.
    ///
    /// On success returns the previous active branch; subsequent
    /// [`Self::session`] calls target the adopted branch. Reopening a Directory
    /// Home begins on the durable root product branch. On refusal returns the
    /// preview fork intact alongside the exact adoption denial (check
    /// [`WorthQueryPreviewAdoptDenial::is_stale_head`]).
    pub fn adopt_preview<'home>(
        &'home self,
        preview: WorthQueryPreviewFork<'home, Schema>,
    ) -> Result<WorthQueryProductBranch, WorthQueryPreviewAdoptFailure<'home, Schema>> {
        if preview.mode == PreviewMode::ReadOverlay {
            return Err(WorthQueryPreviewAdoptFailure {
                preview,
                denial: WorthQueryPreviewAdoptDenial::ReadOverlay,
            });
        }
        let WorthQueryPreviewFork {
            label,
            mode,
            handle,
            expected,
        } = preview;
        let mut slot = Some(expected);
        let scope = fresh_preview_scope(self.primary_graph().runtime_clock().admission_clock());
        let result = self
            .primary_graph()
            .with_application_completion(&scope, |phase| {
                let candidate = slot.take().expect("advancement runs once");
                let mut head = self
                    .active_head
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                candidate.adopt(&mut head, &phase)
            },
        );
        match result {
            Ok(Ok(previous)) => Ok(previous),
            Ok(Err(failure)) => {
                let (candidate, denial) = failure.into_parts();
                Err(WorthQueryPreviewAdoptFailure {
                    preview: WorthQueryPreviewFork {
                        label,
                        mode,
                        handle,
                        expected: candidate,
                    },
                    denial: WorthQueryPreviewAdoptDenial::Adoption(denial),
                })
            }
            Err(denial) => Err(WorthQueryPreviewAdoptFailure {
                preview: WorthQueryPreviewFork {
                    label,
                    mode,
                    handle,
                    expected: slot.take().expect("failed advancement preserved preview"),
                },
                denial: WorthQueryPreviewAdoptDenial::Advancement(denial),
            }),
        }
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
        let head = self
            .active_head
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *head == branch {
            return Err(WorthQueryPreviewDiscardDenial::ActiveBranchProtected);
        }
        let scope = fresh_preview_scope(self.primary_graph().runtime_clock().admission_clock());
        let result = self
            .primary_graph()
            .with_application_completion(&scope, |phase| {
                self.primary_graph()
                    .on_branch(branch)
                    .close(&phase)
                    .map_err(WorthQueryPreviewDiscardDenial::Close)
            })
            .map_err(WorthQueryPreviewDiscardDenial::Advancement)?;
        drop(head);
        result
    }
}
