//! Preview comparison over independently admitted branch and metadata reads.
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::{
        ApplicationHistoryQueryBinding, ApplicationQueryBinding, ApplicationQueryIntent,
        ApplicationQueryScopeBinding, ApplicationQueryScopeResolution,
    },
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::{
    graph_inspection::WorthQueryEntityLineagePurpose,
    primary_graph::WorthQueryApplicationProjection,
};
use worth_query_publication::facade::application_entry::WorthQueryGovernedHistoryDenial;
use worth_relational::facade::lineage::classify_disclosed_branch_divergence;
use worth_runtime_world::facade::CompositeCommitIdentity;

use super::{WorthQueryHostSession, WorthQuerySessionSnapshotDenial};
use crate::{
    application_home::WorthQueryPreviewFork,
    audit::entity_lineage::{Row, WorthQueryEntityLineageRequest},
};

pub use worth_relational::facade::lineage::DisclosedEntityBranchChange;

type Binding<S, I> = <I as ApplicationQueryIntent<S>>::Binding;
type Marker<S, I> = <Binding<S, I> as ApplicationQueryBinding<S>>::Query;
type Scope<S, I> = <Binding<S, I> as ApplicationQueryBinding<S>>::ScopeBinding;

/// Differences in the disclosed projections of two exact branch commits.
#[derive(Debug)]
pub struct WorthQueryPreviewBranchDivergence {
    pub main_commit: CompositeCommitIdentity,
    pub preview_commit: CompositeCommitIdentity,
    pub changes: Vec<DisclosedEntityBranchChange>,
}

#[derive(Debug)]
pub enum WorthQueryPreviewBranchDivergenceDenial {
    ForeignHome,
    MainSnapshot(WorthQuerySessionSnapshotDenial),
    PreviewSnapshot(WorthQuerySessionSnapshotDenial),
    MainRead(WorthQueryGovernedHistoryDenial),
    PreviewRead(WorthQueryGovernedHistoryDenial),
}

impl<Schema, Intent, RC, RO, RI, MC, MO, MI>
    WorthQueryEntityLineageRequest<Schema, Intent, RC, RO, RI, MC, MO, MI>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema> + Clone,
    Scope<Schema, Intent>: ApplicationQueryScopeResolution<
        Schema,
        <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
    >,
    Row<Schema, Intent>:
        WorthQueryApplicationProjection<Schema, Marker<Schema, Intent>> + PartialEq,
    RO: ApplicationOperationMarkerIdentity<Schema> + 'static,
    RO::InputBinding: ApplicationStructuredValueBinding<Value = RI>,
    RI: ApplicationCapabilityRequest<
            Schema,
            RC,
            Scope = <Scope<Schema, Intent> as ApplicationQueryScopeBinding<Schema>>::Scope,
        > + Clone
        + 'static,
    MO: ApplicationOperationMarkerIdentity<Schema> + 'static,
    MO::InputBinding: ApplicationStructuredValueBinding<Value = MI>,
    MI: ApplicationCapabilityRequest<
            Schema,
            MC,
            Scope = <Scope<Schema, Intent> as ApplicationQueryScopeBinding<Schema>>::Scope,
        > + Clone
        + 'static,
{
    /// Compare a preview with the active Home branch. Both branches must
    /// freshly grant the subject read, history metadata and Preview influence.
    pub fn compare_preview_to_main<'home, History, Program>(
        &self,
        session: &WorthQueryHostSession<'home, Schema, Program>,
        preview: &WorthQueryPreviewFork<'home, Schema>,
    ) -> Result<WorthQueryPreviewBranchDivergence, WorthQueryPreviewBranchDivergenceDenial>
    where
        History: ApplicationHistoryQueryBinding<Schema, SubjectRead = Intent::Binding>,
    {
        use WorthQueryPreviewBranchDivergenceDenial as Denial;
        let home = session
            .home()
            .filter(|home| preview.belongs_to(home.primary_graph()))
            .ok_or(Denial::ForeignHome)?;
        let main = session.for_branch(home.active_branch());
        let candidate = session.for_branch(preview.selected_branch());
        let main_pin = main.snapshot().map_err(Denial::MainSnapshot)?;
        let preview_pin = candidate.snapshot().map_err(Denial::PreviewSnapshot)?;
        let main = self
            .resolve_in::<History, _>(
                &main,
                Some(&main_pin.observation),
                WorthQueryEntityLineagePurpose::Preview,
            )
            .map_err(Denial::MainRead)?;
        let candidate = self
            .resolve_in::<History, _>(
                &candidate,
                Some(&preview_pin.observation),
                WorthQueryEntityLineagePurpose::Preview,
            )
            .map_err(Denial::PreviewRead)?;
        let main = main
            .subjects
            .into_iter()
            .map(|(lineage, row)| (lineage.entity, (lineage.lineage, row)))
            .collect();
        let candidate = candidate
            .subjects
            .into_iter()
            .map(|(lineage, row)| (lineage.entity, (lineage.lineage, row)))
            .collect();
        Ok(WorthQueryPreviewBranchDivergence {
            main_commit: main_pin.selected_commit().clone(),
            preview_commit: preview_pin.selected_commit().clone(),
            changes: classify_disclosed_branch_divergence(&main, &candidate),
        })
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryPreviewBranchDivergenceDenial, "query.host.preview.divergence", "Preview branch history could not be compared.",
    match {
        Self::MainSnapshot(cause) => (from cause),
        Self::PreviewSnapshot(cause) => (from cause),
        Self::MainRead(cause) => (from cause),
        Self::PreviewRead(cause) => (from cause),
        Self::ForeignHome => (Authorization),
    }
);
