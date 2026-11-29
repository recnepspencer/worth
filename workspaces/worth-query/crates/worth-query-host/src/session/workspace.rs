//! One private gesture backed by the existing World fork and preview custody.

use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableProductBranchIdentity, DurableProductBranchIncarnation,
    DurableProductReferenceGeneration,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::product::WorthQueryProductBranchCloseReceipt;
use worth_query_execution::facade::product::WorthQueryProductBranchReadIdentity;

pub use worth_foundational::facade::DurableProductBranchReference as ProductRef;

use crate::application_home::{
    WorthQueryApplicationHome, WorthQueryPreviewDiscardFailure, WorthQueryPreviewFork,
    WorthQueryPreviewForkDenial, with_default_preview_deadline,
};

use super::WorthQueryHostSession;

pub struct SessionWorkspace<'call, 'home, S: ApplicationSchema, P> {
    session: &'call WorthQueryHostSession<'home, S, P>,
}

#[derive(Debug)]
pub enum SessionWorkspaceDenial {
    HomeRequired,
    ActiveBranchRequired,
    AuthenticationExpired,
    Preview(WorthQueryPreviewForkDenial),
}

worth_query_admission::query_denial_report!(
    SessionWorkspaceDenial, "query.host.workspace", "The workspace gesture could not start.",
    match {
        Self::HomeRequired | Self::ActiveBranchRequired => (Conflict),
        Self::AuthenticationExpired => (Authorization),
        Self::Preview(cause) => (from cause),
    }
);

/// The original preview fork for one gesture, carrying its Session and Home.
#[must_use = "complete or cancel the workspace gesture"]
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
    /// Reserve an isolated Relational branch from the Session's exact active branch.
    /// Creation waits for busy publication for up to 15 seconds if the Session has no deadline.
    pub fn begin_gesture(
        &self,
        label: impl Into<String>,
    ) -> Result<PersonalWorkspacePermit<'call, 'home, S, P>, SessionWorkspaceDenial> {
        use SessionWorkspaceDenial as Denial;
        let session = self.session;
        let home = session.home().ok_or(Denial::HomeRequired)?;
        let branch = session.branch();
        if branch != home.active_branch() {
            return Err(Denial::ActiveBranchRequired);
        }
        if session.call_principal().is_expired() {
            return Err(Denial::AuthenticationExpired);
        }
        let scope = with_default_preview_deadline(session.fresh_scope());
        let lease = session
            .open_lease(&scope)
            .map_err(|cause| Denial::Preview(WorthQueryPreviewForkDenial::Advancement(cause)))?;
        let preview = home
            .fork_workspace_gesture(label.into(), branch, &scope, &lease)
            .map_err(Denial::Preview)?;
        Ok(PersonalWorkspacePermit {
            session,
            home,
            preview,
        })
    }
}

impl<'home, S: ApplicationSchema, P> PersonalWorkspacePermit<'_, 'home, S, P> {
    pub fn source(&self) -> WorthQueryProductBranchReadIdentity {
        self.preview.expected_source()
    }

    /// The durable description of the source head for a Directory gesture.
    pub fn product_ref(&self) -> Option<ProductRef> {
        let source = self.source();
        let branch = source.branch_identity();
        let owner = branch.owner_identity().durable()?;
        ProductRef::from_recorded(
            DurableProductBranchIdentity::from_recorded(owner, branch.name().as_str().to_owned())
                .ok()?,
            DurableProductBranchIncarnation::from_recorded(
                owner,
                source.lifecycle_incarnation().ordinal(),
            ),
            DurableProductReferenceGeneration::from_recorded(source.reference_generation().get()),
            DurableCompositeCommitIdentity::from_recorded(
                owner,
                source.selected_commit().ordinal(),
            ),
        )
        .ok()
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
