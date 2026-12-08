//! `'static` modal gestures: an isolated fork an interactive session keeps
//! across calls. The gesture
//! holds its Home, so the Home refuses to retire while it is live. Every
//! operation re-admits the session's principal on the fork, and adoption
//! compare-and-swaps the parent head the fork was taken from.
use std::sync::Arc;

use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        BranchedMutationBinding, NoApplicationMutationSource,
    },
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::application_home_integration::{
    home_branch_observation, home_product_branch,
};
use worth_query_execution::facade::product::{
    WorthQueryProductBranch, WorthQueryProductBranchCloseReceipt,
    WorthQueryProductBranchReadIdentity, WorthQueryWorkspaceGestureFork,
};

use super::owned_session::OwnedRuntime;
use super::workspace::SessionWorkspaceDenial;
use super::{
    SessionHome, SessionSettings, UndoHeadToken, WorthQueryAutoIdempotencyKey,
    WorthQueryHostSession, WorthQueryOwnedSession, WorthQuerySessionCommit,
    WorthQuerySessionRunDenial,
};
use crate::application_home::branch_catalog::admit_workspace_head_read;
use crate::application_home::gesture_authorization::{authorize, GestureAction};
use crate::application_home::owned_holds::OwnedRuntimeHolds;
use crate::application_home::{
    fresh_preview_scope, with_default_preview_deadline, DetachedPreviewFork, HomeInner,
    PreviewAdoption, SettledPreview, WorthQueryApplicationHome, WorthQueryPreviewAdoptDenial,
    WorthQueryPreviewDiscardDenial, WorthQueryPreviewForkDenial,
};
use crate::program::InstallableProgram;
use worth_runtime_world::facade::{CompositeCommitIdentity, ProductBranchObservation};

mod pin;
mod preview;
pub use pin::WorkspaceGestureAdoption;
pub use preview::OwnedPreviewSubscription;

type MutationResult<Schema, Intent> =
    <<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<
        Schema,
    >>::Result;
type MutationDenial<Schema, Intent> =
    <<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<
        Schema,
    >>::Denial;

/// One modal gesture. Settle it with [`Self::adopt`], [`Self::adopt_and_pin`]
/// or [`Self::cancel`]. Dropping it releases previews. Use cancel to retire
/// the fork immediately. A Directory Home retires abandoned forks on open.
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

/// The exact workspace head at gesture settlement or conflict observation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceHeadReceipt {
    pub branch: WorthQueryProductBranch,
    pub commit: CompositeCommitIdentity,
    head_token: UndoHeadToken,
}

impl WorkspaceHeadReceipt {
    pub(crate) fn of(head: &ProductBranchObservation) -> Self {
        Self {
            branch: home_product_branch(head.lifecycle_incarnation()),
            commit: *head.selected_commit(),
            head_token: UndoHeadToken::of(head),
        }
    }

    /// The recorded head for undo, redo, or a keyed write via `expected_head()`.
    pub const fn head_token(&self) -> UndoHeadToken {
        self.head_token
    }
}

/// Why a gesture did not adopt; the gesture is returned intact.
#[derive(Debug)]
pub enum WorkspaceGestureAdoptDenial {
    /// The parent branch advanced or the workspace head moved since the fork
    /// was taken. Cancel, or begin a fresh gesture from `actual`.
    ParentBranchAdvanced {
        actual: Option<WorkspaceHeadReceipt>,
    },
    AuthenticationExpired,
    Adoption(WorthQueryPreviewAdoptDenial),
    Fork(WorthQueryPreviewForkDenial),
}

worth_query_admission::query_denial_report!(
    WorkspaceGestureAdoptDenial, "query.host.workspace.gesture", "The workspace gesture did not adopt.",
    match {
        Self::ParentBranchAdvanced { .. } => (Conflict),
        Self::AuthenticationExpired => (Authorization),
        Self::Adoption(cause) => (from cause),
        Self::Fork(cause) => (from cause),
    }
);

impl<Schema, Program> WorthQueryOwnedSession<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    /// Fork the session's personal workspace branch for a modal gesture.
    /// Fork creation waits up to 15 seconds when the session has no deadline.
    pub fn begin_gesture(
        &self,
        label: impl Into<String>,
    ) -> Result<OwnedWorkspaceGesture<Schema, Program>, SessionWorkspaceDenial>
    where
        Program: InstallableProgram<Schema = Schema>,
    {
        use SessionWorkspaceDenial as Denial;
        if self.custody().is_fork() {
            return Err(Denial::Branch(
                crate::application_home::branch_catalog::BranchDenial::ForkConfined,
            ));
        }
        let home = self.custody().attached().ok_or(Denial::HomeClosed)?;
        let settings = self.call_settings(&home);
        let session = WorthQueryHostSession {
            home: SessionHome::of_home(&home),
            settings,
        };
        let principal = session.call_principal();
        if principal.is_expired() {
            return Err(Denial::AuthenticationExpired);
        }
        let label = label.into();
        if !WorthQueryWorkspaceGestureFork::valid_label(&label) {
            return Err(Denial::InvalidLabel);
        }
        let parent = session.branch();
        let scope = with_default_preview_deadline(session.fresh_scope())
            .bounded_by(principal.valid_until());
        let lease = session
            .open_lease(&scope)
            .map_err(|cause| Denial::Preview(WorthQueryPreviewForkDenial::Advancement(cause)))?;
        let preview = home
            .fork_workspace_gesture(label, parent, &scope, &lease, |phase| {
                authorize(&session, &principal, &scope, phase, GestureAction::Begin)
            })?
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
    ///
    /// Use [`WorthQueryHostSession::batch`] with the usual output graph to
    /// settle required outputs on the fork. Querying that session reads the
    /// settled fork head. The parent stays at the fork base until another
    /// writer moves it or this gesture is adopted.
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
            BranchedMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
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
    /// fork base. Returns the exact settled head and attempts to close the
    /// superseded branch. A close refusal leaves the adoption committed. A
    /// refused adoption leaves the fork's live previews open.
    pub fn adopt(self) -> Result<WorkspaceHeadReceipt, (Self, WorkspaceGestureAdoptDenial)>
    where
        Program: InstallableProgram<Schema = Schema>,
    {
        self.adopt_preview(false)
            .map(|settled| settled.head)
            .map_err(|denial| *denial)
    }

    fn adopt_preview(
        mut self,
        pin: bool,
    ) -> Result<SettledPreview, Box<(Self, WorkspaceGestureAdoptDenial)>>
    where
        Program: InstallableProgram<Schema = Schema>,
    {
        use WorkspaceGestureAdoptDenial as Denial;
        let home = WorthQueryApplicationHome::lend(Arc::clone(&self.home));
        let session = WorthQueryHostSession {
            home: SessionHome::of_home(&home),
            settings: self.settings.clone(),
        }
        .on_branch(self.parent);
        let principal = session.call_principal();
        if principal.is_expired() {
            return Err((self, Denial::AuthenticationExpired).into());
        }
        let scope = fresh_preview_scope(home.graph_runtime().runtime_clock().admission_clock())
            .bounded_by(principal.valid_until());
        let lease = match session.open_lease(&scope) {
            Ok(lease) => lease,
            Err(cause) => {
                return Err((
                    self,
                    Denial::Adoption(WorthQueryPreviewAdoptDenial::Advancement(cause)),
                )
                    .into())
            }
        };
        let preview = match self.take_preview().resume(&home) {
            Ok(preview) => preview,
            Err(preview) => {
                self.preview = Some(preview);
                return Err((self, Denial::Fork(WorthQueryPreviewForkDenial::ForeignHome)).into());
            }
        };
        let identity = principal.identity();
        let mode = PreviewAdoption::Gesture {
            holds: &self.previews,
            principal: crate::application_home::branch_catalog::reference_move_digest([
                identity.issuer().as_bytes(),
                identity.subject().as_bytes(),
            ]),
            pin,
        };
        let failure = match home.adopt_preview_with_head(
            preview,
            &scope,
            worth_execution::ExecutionAllocationPolicy::Execution(&lease),
            |phase| authorize(&session, &principal, &scope, phase, GestureAction::Adopt),
            mode,
        ) {
            Ok(settled) => {
                if let Some(previous) = settled.previous {
                    let _ = home.close_branch(previous);
                }
                return Ok(settled);
            }
            Err(failure) => failure,
        };
        let (preview, denial) = failure.into_parts();
        self.preview = Some(preview.detach());
        drop(lease);
        drop(principal);
        drop(session);
        drop(home);
        if matches!(
            &denial,
            WorthQueryPreviewAdoptDenial::Authorization(
                SessionWorkspaceDenial::AuthenticationExpired
            )
        ) {
            return Err((self, Denial::AuthenticationExpired).into());
        }
        if denial.is_stale_head() {
            let actual = self.observe_head();
            return Err((self, Denial::ParentBranchAdvanced { actual }).into());
        }
        Err((self, Denial::Adoption(denial)).into())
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

    fn observe_head(&self) -> Option<WorkspaceHeadReceipt>
    where
        Program: InstallableProgram<Schema = Schema>,
    {
        let home = WorthQueryApplicationHome::lend(Arc::clone(&self.home));
        let head = {
            let _root_change = home.lock_root_change();
            if self.parent != home.active_branch() && !self.preview().is_named_gesture() {
                return None;
            }
            home_branch_observation(home.graph_runtime(), self.parent).ok()?
        };
        let session = WorthQueryHostSession {
            home: SessionHome::of_home(&home),
            settings: self.settings.clone(),
        }
        .on_branch(self.parent);
        admit_workspace_head_read(&session).ok()?;
        Some(WorkspaceHeadReceipt::of(&head))
    }
}

impl<Schema: ApplicationSchema, Program> Drop for OwnedWorkspaceGesture<Schema, Program> {
    fn drop(&mut self) {
        self.previews.release_all();
    }
}
