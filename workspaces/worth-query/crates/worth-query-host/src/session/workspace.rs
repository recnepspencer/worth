//! A session's workspace provides modal gestures on the serving branch.

use crate::application_home::WorthQueryPreviewForkDenial;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
#[cfg(feature = "gestures-undo")]
use worth_query_execution::facade::product::{
    WorthQueryProductBranchCloseReceipt, WorthQueryProductBranchReadIdentity,
    WorthQueryWorkspaceGestureFork,
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementDenial,
    product::{WorthQueryProductBranch, WorthQueryProductBranchInventoryDenial},
};

pub use worth_foundational::facade::DurableProductBranchReference as ProductRef;

#[cfg(feature = "gestures-undo")]
use crate::application_home::{
    with_default_preview_deadline, WorthQueryApplicationHome, WorthQueryPreviewDiscardFailure,
    WorthQueryPreviewFork,
};

use super::WorthQueryHostSession;
#[cfg(feature = "gestures-undo")]
use crate::program::InstallableProgram;

pub struct SessionWorkspace<'call, 'home, S: ApplicationSchema, P> {
    session: &'call WorthQueryHostSession<'home, S, P>,
}

#[derive(Debug)]
pub enum SessionWorkspaceDenial {
    /// The owned session's Home closed.
    HomeClosed,
    /// A gesture must start on the serving branch.
    ActiveBranchRequired,
    AuthenticationExpired,
    SharedBranch,
    Branch(crate::application_home::branch_catalog::BranchDenial),
    Fork(crate::application_home::environment_fork::ForkDenial),
    /// Labels must be nonblank and use at most 64 ASCII letters, digits, spaces, `_` or `-`.
    InvalidLabel,
    Preview(WorthQueryPreviewForkDenial),
    Advancement(WorthQueryAdvancementDenial),
    Inventory(WorthQueryProductBranchInventoryDenial),
}

worth_query_admission::query_denial_report!(
    SessionWorkspaceDenial, "query.host.workspace", "The workspace operation could not complete.",
    match {
        Self::HomeClosed => (NotFound),
        Self::ActiveBranchRequired => (Conflict),
        Self::AuthenticationExpired => (Authorization),
        Self::SharedBranch => (Conflict),
        Self::Branch(cause) => (from cause),
        Self::Fork(cause) => (from cause),
        Self::InvalidLabel => (InvalidInput),
        Self::Preview(cause) => (from cause),
        Self::Advancement(cause) => (from cause),
        Self::Inventory(_) => (Unavailable),
    }
);

impl From<WorthQueryPreviewForkDenial> for SessionWorkspaceDenial {
    fn from(cause: WorthQueryPreviewForkDenial) -> Self {
        Self::Preview(cause)
    }
}

/// The original preview fork for one gesture, carrying its Session and Home.
#[must_use = "complete or cancel the workspace gesture"]
#[cfg(feature = "gestures-undo")]
pub struct PersonalWorkspacePermit<'call, 'home, S: ApplicationSchema, P> {
    session: &'call WorthQueryHostSession<'home, S, P>,
    home: &'home WorthQueryApplicationHome<S, P>,
    preview: WorthQueryPreviewFork<'home, S>,
}

impl<'home, S: ApplicationSchema, P> WorthQueryHostSession<'home, S, P> {
    pub fn workspace(&self) -> SessionWorkspace<'_, 'home, S, P> {
        SessionWorkspace { session: self }
    }
}

impl<'call, 'home, S: ApplicationSchema, P> SessionWorkspace<'call, 'home, S, P> {
    /// Live gesture forks that have not been adopted or discarded.
    pub fn unsettled_gestures(
        &self,
    ) -> Result<Vec<WorthQueryProductBranch>, SessionWorkspaceDenial> {
        let session = self.session;
        let branches = session.home.graph_runtime().branches();
        session
            .with_funded_advancement(&session.fresh_scope(), |phase| {
                branches.unsettled_workspace_gestures(&phase)
            })
            .map_err(SessionWorkspaceDenial::Advancement)?
            .map_err(SessionWorkspaceDenial::Inventory)
    }

    /// Reserve an isolated Relational branch from the exact serving head.
    /// Creation waits for busy
    /// publication for up to 15 seconds if the Session has no deadline; the
    /// gesture itself never times out.
    #[cfg(feature = "gestures-undo")]
    pub fn begin_gesture(
        &self,
        label: impl Into<String>,
    ) -> Result<PersonalWorkspacePermit<'call, 'home, S, P>, SessionWorkspaceDenial>
    where
        P: InstallableProgram<Schema = S>,
    {
        use SessionWorkspaceDenial as Denial;
        let session = self.session;
        let home = session.home().ok_or(Denial::ActiveBranchRequired)?;
        let branch = session.branch();
        if branch != home.active_branch() {
            return Err(Denial::ActiveBranchRequired);
        }
        let principal = session.call_principal();
        if principal.is_expired() {
            return Err(Denial::AuthenticationExpired);
        }
        let label = label.into();
        if !WorthQueryWorkspaceGestureFork::valid_label(&label) {
            return Err(Denial::InvalidLabel);
        }
        let scope = with_default_preview_deadline(session.fresh_scope())
            .bounded_by(principal.valid_until());
        let lease = session
            .open_lease(&scope)
            .map_err(|cause| Denial::Preview(WorthQueryPreviewForkDenial::Advancement(cause)))?;
        let preview = home.fork_workspace_gesture(label, branch, &scope, &lease, |phase| {
            crate::application_home::gesture_authorization::authorize(
                session,
                &principal,
                &scope,
                phase,
                crate::application_home::gesture_authorization::GestureAction::Begin,
            )
        })?;
        Ok(PersonalWorkspacePermit {
            session,
            home,
            preview,
        })
    }
}

#[cfg(feature = "gestures-undo")]
impl<'home, S: ApplicationSchema, P> PersonalWorkspacePermit<'_, 'home, S, P> {
    pub fn source(&self) -> WorthQueryProductBranchReadIdentity {
        self.preview.expected_source()
    }

    /// The durable description of the source head for a Directory gesture.
    pub fn product_ref(
        &self,
    ) -> Result<Option<ProductRef>, worth_runtime_world::facade::WorldDurableMediumDenial> {
        self.preview.source_product_reference()
    }

    /// Lend a Session targeting the gesture's isolated branch. Every operation
    /// re-admits its own principal, policy and disclosure.
    pub fn select_workspace_target(&self) -> WorthQueryHostSession<'_, S, P> {
        self.session.for_branch(self.preview.selected_branch())
    }

    /// Return the exact preview for explicit adoption by the Home operator.
    pub fn complete(self) -> WorthQueryPreviewFork<'home, S> {
        self.preview
    }

    /// Discard the isolated branch using its original owner.
    pub fn cancel(
        self,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryPreviewDiscardFailure<'home, S>>
    {
        self.preview.discard(self.home)
    }
}
