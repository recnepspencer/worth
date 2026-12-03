//! `'static` modal gestures: an isolated fork a desktop value keeps across
//! frames (enter Sketch Mode, make edits, then Finish or Escape). The gesture
//! holds its Home, so the Home refuses to retire while it is live. Every
//! operation re-admits the session's principal on the fork, and adoption
//! compare-and-swaps the parent head the fork was taken from.
use std::sync::Arc;

use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        NoApplicationMutationSource,
    },
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::product::{
    WorthQueryProductBranch, WorthQueryProductBranchCloseReceipt,
    WorthQueryProductBranchReadIdentity, WorthQueryWorkspaceBranchName,
};

use super::owned_session::OwnedRuntime;
use super::workspace::SessionWorkspaceDenial;
use super::{
    SessionHome, SessionSettings, WorthQueryAutoIdempotencyKey, WorthQueryHostSession,
    WorthQueryOwnedSession, WorthQuerySessionCommit, WorthQuerySessionRunDenial,
};
use crate::application_home::diagnostics::WorkLedgerSummary;
use crate::application_home::owned_holds::OwnedRuntimeHolds;
use crate::application_home::{
    fresh_preview_scope, with_default_preview_deadline, DetachedPreviewFork, HomeInner,
    WorthQueryApplicationHome, WorthQueryPreviewAdoptDenial, WorthQueryPreviewDiscardDenial,
    WorthQueryPreviewForkDenial,
};
use worth_runtime_world::facade::CompositeCommitIdentity;

mod preview;
pub use preview::OwnedPreviewSubscription;

type MutationResult<Schema, Intent> =
    <<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<
        Schema,
    >>::Result;
type MutationDenial<Schema, Intent> =
    <<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<
        Schema,
    >>::Denial;

/// One modal gesture. Settle it with [`Self::adopt`] or [`Self::cancel`];
/// dropping it attempts to discard the fork. A preview opened on another
/// thread can defer discard until the Home next reopens.
#[must_use = "adopt or cancel the workspace gesture"]
pub struct OwnedWorkspaceGesture<Schema: ApplicationSchema, Program> {
    home: Arc<HomeInner<Schema, Program>>,
    preview: Option<DetachedPreviewFork<Schema>>,
    parent: WorthQueryProductBranch,
    settings: SessionSettings<Schema>,
    /// The Home attachment of the session that began this gesture.
    custody: Arc<OwnedRuntime<Schema, Program>>,
    /// Live previews of the fork, released as it settles.
    previews: OwnedRuntimeHolds,
}

/// The serving branch and exact commit at gesture adoption or conflict observation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceHeadReceipt {
    pub branch: WorthQueryProductBranch,
    pub commit: CompositeCommitIdentity,
}

/// Why a gesture did not adopt; the gesture is returned intact.
#[derive(Debug)]
pub enum WorkspaceGestureAdoptDenial {
    /// The parent branch advanced or the workspace head moved since the fork
    /// was taken. Cancel, or begin a fresh gesture from `actual`.
    ParentBranchAdvanced {
        actual: Option<WorkspaceHeadReceipt>,
    },
    Adoption(WorthQueryPreviewAdoptDenial),
    Fork(WorthQueryPreviewForkDenial),
}

worth_query_admission::query_denial_report!(
    WorkspaceGestureAdoptDenial, "query.host.workspace.gesture", "The workspace gesture did not adopt.",
    match {
        Self::ParentBranchAdvanced { .. } => (Conflict),
        Self::Adoption(cause) => (from cause),
        Self::Fork(cause) => (from cause),
    }
);

impl<Schema, Program> WorthQueryOwnedSession<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    /// Fork the serving branch for a modal gesture.
    /// Fork creation waits up to 15 seconds when the session has no deadline.
    pub fn begin_gesture(
        &self,
        label: impl Into<String>,
    ) -> Result<OwnedWorkspaceGesture<Schema, Program>, SessionWorkspaceDenial> {
        use SessionWorkspaceDenial as Denial;
        let home = self.custody().attached().ok_or(Denial::HomeClosed)?;
        let settings = self.call_settings(&home);
        if !settings.follows_workspace && settings.branch != home.active_branch() {
            return Err(Denial::ActiveBranchRequired);
        }
        let session = WorthQueryHostSession {
            home: SessionHome::of_home(&home),
            settings,
        };
        if session.call_principal().is_expired() {
            return Err(Denial::AuthenticationExpired);
        }
        let label = label.into();
        if !WorthQueryWorkspaceBranchName::valid_label(&label) {
            return Err(Denial::InvalidLabel);
        }
        let parent = session.branch();
        let scope = with_default_preview_deadline(session.fresh_scope());
        let lease = session
            .open_lease(&scope)
            .map_err(|cause| Denial::Preview(WorthQueryPreviewForkDenial::Advancement(cause)))?;
        let preview = home
            .fork_workspace_gesture(label, parent, &scope, &lease)
            .map_err(Denial::Preview)?
            .detach();
        let settings = session.on_branch(preview.branch()).settings;
        drop(lease);
        Ok(OwnedWorkspaceGesture {
            home: home.share(),
            preview: Some(preview),
            parent,
            settings,
            custody: Arc::clone(self.custody()),
            previews: OwnedRuntimeHolds::default(),
        })
    }
}

impl<Schema, Program> OwnedWorkspaceGesture<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    /// The exact parent head this gesture was forked from.
    pub fn fork_base(&self) -> &WorthQueryProductBranchReadIdentity {
        self.preview().expected_source()
    }

    /// Lend a session on the gesture's fork for one call; every operation
    /// re-admits the session's principal, policy and disclosure.
    pub fn with_session<R>(
        &self,
        body: impl FnOnce(&WorthQueryHostSession<'_, Schema, Program>) -> R,
    ) -> R {
        let home = WorthQueryApplicationHome::lend(Arc::clone(&self.home));
        body(&WorthQueryHostSession {
            home: SessionHome::of_home(&home),
            settings: self.settings.clone(),
        })
    }

    /// [`WorthQueryHostSession::run`] on the gesture's fork.
    pub fn run<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQuerySessionCommit<MutationResult<Schema, Intent>>,
        WorthQuerySessionRunDenial<MutationDenial<Schema, Intent>>,
    >
    where
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Intent::Binding:
            ApplicationMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        self.with_session(|session| session.run(intent))
    }

    /// Adopt the fork as the workspace head if the parent head is still the
    /// fork base. Returns the exact adopted commit and attempts to close the
    /// superseded branch. A close refusal leaves the adoption committed. A
    /// refused adoption leaves the fork's live previews open.
    pub fn adopt(mut self) -> Result<WorkspaceHeadReceipt, (Self, WorkspaceGestureAdoptDenial)> {
        use WorkspaceGestureAdoptDenial as Denial;
        let home = WorthQueryApplicationHome::lend(Arc::clone(&self.home));
        if home.active_branch() != self.parent {
            drop(home);
            let actual = self.observe_head();
            return Err((self, Denial::ParentBranchAdvanced { actual }));
        }
        let preview = match self.take_preview().resume(&home) {
            Ok(preview) => preview,
            Err(preview) => {
                self.preview = Some(preview);
                drop(home);
                return Err((self, Denial::Fork(WorthQueryPreviewForkDenial::ForeignHome)));
            }
        };
        let branch = preview.selected_branch();
        let taps = &home.transaction_taps;
        let failure = match home.adopt_preview_with_head(preview, |head| {
            if taps.is_active() {
                // Adoption selects a settled fork. Its edits already reported their
                // own work; the root switch runs no declared work from the ledger.
                taps.publish_workspace_movement(
                    "adopt_gesture",
                    head,
                    WorkLedgerSummary::default(),
                );
            }
        }) {
            Ok((previous, commit)) => {
                let _ = home.close_branch(previous);
                return Ok(WorkspaceHeadReceipt { branch, commit });
            }
            Err(failure) => failure,
        };
        let (preview, denial) = failure.into_parts();
        self.preview = Some(preview.detach());
        drop(home);
        if denial.is_stale_head() {
            let actual = self.observe_head();
            return Err((self, Denial::ParentBranchAdvanced { actual }));
        }
        Err((self, Denial::Adoption(denial)))
    }

    /// Discard the fork in O(1); the parent branch is untouched. Its live
    /// previews are released even when the discard is refused.
    pub fn cancel(
        mut self,
    ) -> Result<WorthQueryProductBranchCloseReceipt, (Self, WorthQueryPreviewDiscardDenial)> {
        let home = WorthQueryApplicationHome::lend(Arc::clone(&self.home));
        let preview = match self.take_preview().resume(&home) {
            Ok(preview) => preview,
            Err(preview) => {
                self.preview = Some(preview);
                drop(home);
                return Err((self, WorthQueryPreviewDiscardDenial::ForeignHome));
            }
        };
        self.previews.release_all();
        let discarded = preview.discard(&home).map_err(|failure| {
            let (preview, denial) = failure.into_parts();
            (preview.detach(), denial)
        });
        drop(home);
        discarded.map_err(|(preview, denial)| {
            self.preview = Some(preview);
            (self, denial)
        })
    }

    fn preview(&self) -> &DetachedPreviewFork<Schema> {
        self.preview
            .as_ref()
            .expect("an unsettled gesture holds its fork")
    }

    fn take_preview(&mut self) -> DetachedPreviewFork<Schema> {
        self.preview
            .take()
            .expect("an unsettled gesture holds its fork")
    }

    fn observe_head(&self) -> Option<WorkspaceHeadReceipt> {
        let home = WorthQueryApplicationHome::lend(Arc::clone(&self.home));
        let graph = home.graph_runtime();
        let scope = fresh_preview_scope(graph.runtime_clock().admission_clock());
        graph
            .with_application_completion(&scope, |phase| {
                let _root_change = home.lock_root_change();
                let branch = home.active_branch();
                let selected = graph.on_branch(branch).select(&phase).ok()?;
                Some(WorkspaceHeadReceipt {
                    branch,
                    commit: selected.retain_application_read().selected_commit().clone(),
                })
            })
            .ok()
            .flatten()
    }
}

impl<Schema: ApplicationSchema, Program> Drop for OwnedWorkspaceGesture<Schema, Program> {
    fn drop(&mut self) {
        self.previews.release_all();
        if let Some(preview) = self.preview.take() {
            let home = WorthQueryApplicationHome::lend(Arc::clone(&self.home));
            if let Ok(preview) = preview.resume(&home) {
                let _ = preview.discard(&home);
            }
        }
    }
}
