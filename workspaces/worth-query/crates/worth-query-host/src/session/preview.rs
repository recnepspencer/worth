//! Authenticated reads and live observation of a Home preview.
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::WorthQueryApplicationProjection;
use worth_query_publication::facade::application_entry::WorthQueryApplicationLiveOpenRequestDenial;
use worth_runtime_bridge::facade::BridgePreviewSessionHandle;

use crate::application_home::{
    PreviewMode, WorthQueryPreviewDiscardFailure, WorthQueryPreviewFork,
    WorthQueryPreviewForkDenial,
};
use worth_query_execution::facade::product::WorthQueryProductBranchCloseReceipt;

use super::{
    QueryBinding, QueryMarker, QueryRow, WorthQueryHostSession, WorthQueryTypedLiveCloseDenial,
    WorthQueryTypedLiveRefreshDenial, WorthQueryTypedLiveSubscription,
};

#[derive(Debug)]
pub enum WorthQueryPreviewSubscriptionDenial {
    Preview(WorthQueryPreviewForkDenial),
    Open(WorthQueryApplicationLiveOpenRequestDenial),
}

/// The Query live observation and its Bridge preview lifecycle.
#[must_use]
pub struct WorthQueryPreviewSubscription<'home, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    pub(super) liveness: worth_runtime_bridge::facade::BridgePreviewSessionLivenessObserver,
    pub(super) branch: worth_query_execution::facade::product::WorthQueryProductBranch,
    pub(super) subscription: Option<WorthQueryTypedLiveSubscription<'home, Schema, Intent>>,
}

impl<'home, Schema, Intent> WorthQueryPreviewSubscription<'home, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
    pub fn current(&self) -> Option<&[QueryRow<Schema, Intent>]> {
        let _active = self.liveness.admit_active_session()?;
        self.subscription.as_ref()?.current()
    }

    pub fn refresh<Program>(
        &mut self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
    ) -> Result<Option<&[QueryRow<Schema, Intent>]>, WorthQueryTypedLiveRefreshDenial> {
        if self.liveness.admit_active_session().is_none() {
            self.subscription.take();
            return Err(WorthQueryTypedLiveRefreshDenial::PreviewClosed);
        }
        let refreshed = self
            .subscription
            .as_mut()
            .ok_or(WorthQueryTypedLiveRefreshDenial::PreviewClosed)?
            .refresh(&session.for_branch(self.branch))
            .map(|rows| rows.is_some());
        let Some(_active) = self.liveness.admit_active_session() else {
            self.subscription.take();
            return Err(WorthQueryTypedLiveRefreshDenial::PreviewClosed);
        };
        Ok(if refreshed? {
            self.subscription
                .as_ref()
                .and_then(|subscription| subscription.current())
        } else {
            None
        })
    }

    /// Whether an owner already released the live subscription.
    #[cfg(feature = "gestures-undo")]
    pub(super) fn is_released(&self) -> bool {
        self.subscription
            .as_ref()
            .is_none_or(WorthQueryTypedLiveSubscription::is_released)
    }

    pub fn close(self) -> Result<(), WorthQueryTypedLiveCloseDenial> {
        self.subscription
            .map_or(Ok(()), |subscription| subscription.close())
    }
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    /// Open a preview of the current main head using this session's stop
    /// scope. An untimed session waits up to 15 seconds for busy publication.
    pub fn fork_preview(
        &self,
        label: impl Into<String>,
        mode: PreviewMode,
    ) -> Result<WorthQueryPreviewFork<'home, Schema>, WorthQueryPreviewForkDenial> {
        self.home()
            .ok_or(WorthQueryPreviewForkDenial::ForeignHome)?
            .fork_preview_with_scope(
                label,
                mode,
                &crate::application_home::with_default_preview_deadline(self.fresh_scope()),
            )
    }

    /// Discard a preview of this session's Home; an owned session's call can
    /// settle the previews it opened.
    pub fn discard_preview(
        &self,
        preview: WorthQueryPreviewFork<'home, Schema>,
    ) -> Result<WorthQueryProductBranchCloseReceipt, WorthQueryPreviewDiscardFailure<'home, Schema>>
    {
        let Some(home) = self.home() else {
            return Err(preview.foreign_discard());
        };
        preview.discard(home)
    }

    pub fn preview_handle<'preview>(
        &self,
        preview: &'preview WorthQueryPreviewFork<'home, Schema>,
    ) -> Result<&'preview BridgePreviewSessionHandle, WorthQueryPreviewForkDenial> {
        preview.bridge_handle_on(self.home.graph_runtime())
    }

    /// Observe a typed preview query through Query's Bridge-backed live lane.
    /// Release the registration before discarding the preview; a gesture's
    /// `OwnedWorkspaceGesture::subscribe_preview`
    /// releases its own when it settles.
    pub fn subscribe_preview<Intent>(
        &self,
        preview: &WorthQueryPreviewFork<'home, Schema>,
        intent: Intent,
    ) -> Result<WorthQueryPreviewSubscription<'home, Schema, Intent>, WorthQueryPreviewSubscriptionDenial>
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
        let handle = self
            .preview_handle(preview)
            .map_err(WorthQueryPreviewSubscriptionDenial::Preview)?;
        let subscription = self
            .for_branch(preview.selected_branch())
            .subscribe(intent)
            .map_err(WorthQueryPreviewSubscriptionDenial::Open)?;
        Ok(WorthQueryPreviewSubscription {
            liveness: handle.liveness_observer(),
            branch: preview.selected_branch(),
            subscription: Some(subscription),
        })
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryPreviewSubscriptionDenial, "query.host.preview.subscribe", "The preview subscription could not open.",
    match {
        Self::Preview(cause) => (from cause),
        Self::Open(cause) => (from cause),
    }
);
