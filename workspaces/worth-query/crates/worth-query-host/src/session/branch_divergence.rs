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
    application_contribution::WorthQueryAdvancementDenial,
    graph_inspection::WorthQueryEntityLineagePurpose,
    primary_graph::WorthQueryApplicationProjection,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationReadObservationDenial, WorthQueryGovernedHistoryDenial,
};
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

impl WorthQueryPreviewBranchDivergence {
    pub fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }
}

#[derive(Debug)]
pub enum WorthQueryPreviewBranchDivergenceDenial {
    ForeignHome,
    Advancement(WorthQueryAdvancementDenial),
    Comparison(worth_execution::WorkCeilingDenial),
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
        let home = session.home().ok_or(Denial::ForeignHome)?;
        if !preview.belongs_to(home.graph_runtime()) {
            return Err(Denial::ForeignHome);
        }
        let scope = session.fresh_scope();
        let principal = session.call_principal();
        let main = session.for_branch(home.active_branch());
        let candidate = session.for_branch(preview.selected_branch());
        let main_request = main.request_as(&principal, &scope);
        let preview_request = candidate.request_as(&principal, &scope);
        session
            .with_funded_advancement(&scope, |phase| {
                let main_pin = main_request
                    .retain_read(&phase)
                    .map_err(WorthQueryApplicationReadObservationDenial::ProductSelection)
                    .map_err(Denial::MainSnapshot)?;
                let preview_pin = preview_request
                    .retain_read(&phase)
                    .map_err(WorthQueryApplicationReadObservationDenial::ProductSelection)
                    .map_err(Denial::PreviewSnapshot)?;
                let purpose = WorthQueryEntityLineagePurpose::Preview;
                let main = self
                    .resolve_in_advancement::<History>(
                        &phase,
                        &main_request,
                        Some(&main_pin),
                        purpose,
                    )
                    .map_err(Denial::MainRead)?;
                let preview = self
                    .resolve_in_advancement::<History>(
                        &phase,
                        &preview_request,
                        Some(&preview_pin),
                        purpose,
                    )
                    .map_err(Denial::PreviewRead)?;
                let execution = phase
                    .checked_execution_request_for(home.graph_runtime().product_runtime())
                    .map_err(Denial::Advancement)?;
                let (changes, _) = execution
                    .run_native_with_checkpoint(|checkpoint| {
                        checkpoint.checkpoint(main.subjects.len() as u64)?;
                        checkpoint.checkpoint(preview.subjects.len() as u64)?;
                        let main = main
                            .subjects
                            .into_iter()
                            .map(|(lineage, row)| (lineage.entity, (lineage.lineage, row)))
                            .collect();
                        let preview = preview
                            .subjects
                            .into_iter()
                            .map(|(lineage, row)| (lineage.entity, (lineage.lineage, row)))
                            .collect();
                        Ok(classify_disclosed_branch_divergence(&main, &preview))
                    })
                    .map_err(Denial::Comparison)?;
                Ok(WorthQueryPreviewBranchDivergence {
                    main_commit: main_pin.selected_commit().clone(),
                    preview_commit: preview_pin.selected_commit().clone(),
                    changes: changes
                        .map_err(worth_execution::WorkCeilingDenial::Stopped)
                        .map_err(Denial::Comparison)?,
                })
            })
            .map_err(Denial::Advancement)?
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryPreviewBranchDivergenceDenial, "query.host.preview.divergence", "Preview branch history could not be compared.",
    match {
        Self::MainSnapshot(cause) => (from cause),
        Self::PreviewSnapshot(cause) => (from cause),
        Self::MainRead(cause) => (from cause),
        Self::PreviewRead(cause) => (from cause),
        Self::Advancement(cause) => (from cause),
        Self::Comparison(cause) => (from cause),
        Self::ForeignHome => (Authorization),
    }
);
