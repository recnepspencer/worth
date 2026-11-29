//! Authenticated reads and live observation of a Home preview.
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::WorthQueryApplicationProjection;
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationLiveOpenRequestDenial, WorthQueryApplicationRequestQueryDenial,
};
use worth_runtime_bridge::facade::BridgePreviewSessionHandle;
use worth_runtime_world::facade::CompositeCommitIdentity;

use crate::application_home::{PreviewMode, WorthQueryPreviewFork, WorthQueryPreviewForkDenial};

use super::{
    QueryBinding, QueryMarker, QueryRow, WorthQueryHostSession, WorthQuerySessionQuery,
    WorthQuerySessionSnapshotDenial, WorthQueryTypedLiveCloseDenial,
    WorthQueryTypedLiveRefreshDenial, WorthQueryTypedLiveSubscription,
};

/// A comparison of two independently admitted Query observations.
#[derive(Debug)]
pub struct WorthQueryPreviewComparison<Row> {
    pub main_commit: CompositeCommitIdentity,
    pub preview_commit: CompositeCommitIdentity,
    pub main: Vec<Row>,
    pub preview: Vec<Row>,
}

impl<Row: PartialEq> WorthQueryPreviewComparison<Row> {
    pub fn has_changes(&self) -> bool {
        self.main != self.preview
    }
}

#[derive(Debug)]
pub enum WorthQueryPreviewComparisonDenial {
    ForeignHome,
    MainSnapshot(WorthQuerySessionSnapshotDenial),
    PreviewSnapshot(WorthQuerySessionSnapshotDenial),
    MainQuery(WorthQueryApplicationRequestQueryDenial),
    PreviewQuery(WorthQueryApplicationRequestQueryDenial),
}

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
    liveness: worth_runtime_bridge::facade::BridgePreviewSessionLivenessObserver,
    branch: worth_query_execution::facade::product::WorthQueryProductBranch,
    subscription: Option<WorthQueryTypedLiveSubscription<'home, Schema, Intent>>,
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
            .expect("active preview subscription")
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

    pub fn close(self) -> Result<(), WorthQueryTypedLiveCloseDenial> {
        self.subscription
            .map_or(Ok(()), |subscription| subscription.close())
    }
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    /// Open a preview of the current main head using this session's stop scope.
    pub fn fork_preview(
        &self,
        label: impl Into<String>,
        mode: PreviewMode,
    ) -> Result<WorthQueryPreviewFork<'home, Schema>, WorthQueryPreviewForkDenial> {
        self.home()
            .ok_or(WorthQueryPreviewForkDenial::ForeignHome)?
            .fork_preview_with_scope(label, mode, &self.fresh_scope())
    }

    pub fn preview_handle<'preview>(
        &self,
        preview: &'preview WorthQueryPreviewFork<'home, Schema>,
    ) -> Result<&'preview BridgePreviewSessionHandle, WorthQueryPreviewForkDenial> {
        preview.bridge_handle_on(self.home.primary_graph())
    }

    /// Compare typed rows at pinned main and preview commits, using fresh
    /// disclosure admission on each side.
    pub fn compare_to_main<Intent>(
        &self,
        preview: &WorthQueryPreviewFork<'home, Schema>,
        intent: Intent,
    ) -> Result<WorthQueryPreviewComparison<Intent::Row>, WorthQueryPreviewComparisonDenial>
    where
        Intent: WorthQuerySessionQuery<Schema> + Clone,
    {
        use WorthQueryPreviewComparisonDenial as Denial;
        let home = self
            .home()
            .filter(|home| preview.belongs_to(home.primary_graph()))
            .ok_or(Denial::ForeignHome)?;
        let main = self.for_branch(home.active_branch());
        let candidate = self.for_branch(preview.selected_branch());
        let main = main.snapshot().map_err(Denial::MainSnapshot)?;
        let candidate = candidate.snapshot().map_err(Denial::PreviewSnapshot)?;
        Ok(WorthQueryPreviewComparison {
            main_commit: main.selected_commit().clone(),
            preview_commit: candidate.selected_commit().clone(),
            main: main.query(intent.clone()).map_err(Denial::MainQuery)?,
            preview: candidate.query(intent).map_err(Denial::PreviewQuery)?,
        })
    }

    /// Observe a typed preview query through Query's Bridge-backed live lane.
    /// The registration must be released before the preview can be settled.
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
    WorthQueryPreviewComparisonDenial, "query.host.preview.compare", "Preview results could not be compared.",
    match {
        Self::MainSnapshot(cause) => (from cause),
        Self::PreviewSnapshot(cause) => (from cause),
        Self::MainQuery(cause) => (from cause),
        Self::PreviewQuery(cause) => (from cause),
        Self::ForeignHome => (Authorization),
    }
);

worth_query_admission::query_denial_report!(
    WorthQueryPreviewSubscriptionDenial, "query.host.preview.subscribe", "The preview subscription could not open.",
    match {
        Self::Preview(cause) => (from cause),
        Self::Open(cause) => (from cause),
    }
);
