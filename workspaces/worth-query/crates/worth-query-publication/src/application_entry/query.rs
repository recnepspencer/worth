use std::num::NonZeroUsize;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase as AdvancementPhase;

use crate::domain_computation::{publish_application_result, WorthQueryPublishedApplicationResult};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationLiveQueryIntent, ApplicationQueryBinding, ApplicationQueryIntent,
        ApplicationQueryScopeResolution,
    },
    application_schema::{ApplicationSchema, ApplicationStructuredValueBinding},
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationProjection, WorthQueryApplicationQueryAccessContext,
    WorthQueryPrimaryGraphApplicationRuntime, WorthQueryPrincipalResolutionMode,
    WorthQueryProductQueryControls,
};

use super::WorthQueryApplicationRequestQueryDenial;

pub(in crate::application_entry) mod admitted;
mod continuation;
mod governance;
mod governed;
mod governed_connectivity;
mod governed_continuation;
mod governed_history;
pub use governed_history::{
    WorthQueryGovernedHistoryCompleteness, WorthQueryGovernedHistoryDenial,
    WorthQueryGovernedHistoryLimits,
};
mod governed_retained;
mod live_admission;
mod live_open;
mod live_whole_result;
mod retained_projection;
pub use retained_projection::WorthQueryApplicationProjectionRetentionRequest;
mod managed_index;
mod projected;
pub use projected::{
    WorthQueryProjectedQuery, WorthQueryProjectedQueryBinding, WorthQueryProjectedValue,
};

/// A query request. `execute` runs it once; `subscribe` opens it live; `limits` bounds its
/// results and work.
pub struct WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent> {
    application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    principal: &'principal WorthQueryAuthenticatedExternalPrincipal<Schema>,
    scope: &'scope WorthQueryRequestScope,
    branch: worth_query_execution::facade::product::WorthQueryProductBranch,
    retained: Option<
        std::sync::Arc<
            worth_query_execution::facade::primary_graph::WorthQueryApplicationReadObservation,
        >,
    >,
    intent: Intent,
    limits: Option<NonZeroUsize>,
    retain_expression_context: bool,
    retain_projection_for_inspection: bool,
    root_window:
        Option<worth_query_execution::facade::primary_graph::WorthQueryApplicationRootWindow>,
}

impl<'application, 'principal, 'scope, Schema, Intent>
    WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
{
    pub(super) const fn new(
        application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        principal: &'principal WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &'scope WorthQueryRequestScope,
        branch: worth_query_execution::facade::product::WorthQueryProductBranch,
        intent: Intent,
    ) -> Self {
        Self {
            application,
            principal,
            scope,
            branch,
            retained: None,
            intent,
            limits: None,
            retain_expression_context: false,
            retain_projection_for_inspection: false,
            root_window: None,
        }
    }

    pub(super) fn new_at(
        application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        principal: &'principal WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &'scope WorthQueryRequestScope,
        branch: worth_query_execution::facade::product::WorthQueryProductBranch,
        observation: std::sync::Arc<
            worth_query_execution::facade::primary_graph::WorthQueryApplicationReadObservation,
        >,
        intent: Intent,
    ) -> Self {
        Self {
            application,
            principal,
            scope,
            branch,
            retained: Some(observation),
            intent,
            limits: None,
            retain_expression_context: false,
            retain_projection_for_inspection: false,
            root_window: None,
        }
    }

    /// Requests narrower ceilings. Values above the installed binding ceiling
    /// are denied before admission.
    pub fn limit_results(mut self, maximum_results: NonZeroUsize) -> Self {
        self.limits = Some(maximum_results);
        self
    }

    /// Reads one keyset window of the ordered rows instead of the complete
    /// result: at most `window.width()` rows strictly after its boundary in
    /// the query's order (declared ordering, then row identity). The width is
    /// bounded by the result ceiling; the collection is not. After a
    /// successful `execute`, `window.take_progress()` reports whether rows
    /// remain and the boundary to resume after. Only a `Many` exact-root or
    /// root-path query pages; a managed-index selection refuses
    /// `RequestMode`, and another kernel reports no progress.
    pub fn window(
        mut self,
        window: worth_query_execution::facade::primary_graph::WorthQueryApplicationRootWindow,
    ) -> Self {
        self.root_window = Some(window);
        self
    }

    /// Explicitly retain the original complete Native disclosed projection for
    /// later inspection. This grants no inspection permission, captures no DTO
    /// and supports only one-shot execution. Unsupported shapes return a typed
    /// execution refusal.
    pub fn retain_projection_for_inspection(
        mut self,
    ) -> WorthQueryApplicationProjectionRetentionRequest<
        'application,
        'principal,
        'scope,
        Schema,
        Intent,
    > {
        self.retain_projection_for_inspection = true;
        WorthQueryApplicationProjectionRetentionRequest::new(self)
    }

    /// Executes an exactly-one query and retains its native expression record
    /// on the observed source, before the application result projector runs.
    /// Incomplete disclosure or unsupported scalar/unit meaning refuses the
    /// request. The context grants no read or mutation permission.
    pub fn execute_with_expression_context(
        mut self,
    ) -> Result<
        WorthQueryPublishedApplicationResult<
            <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
            <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value,
        >,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<Schema, <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity>,
        <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<Schema, <Intent::Binding as ApplicationQueryBinding<Schema>>::Query>,
{
        self.retain_expression_context = true;
        self.execute()
    }

    pub fn execute(
        self,
    ) -> Result<
        WorthQueryPublishedApplicationResult<
            <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
            <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value,
        >,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
            >,
{
        let application = self.application;
        let scope = self.scope;
        application
            .with_application_advancement(scope, |phase| self.execute_in_advancement(&phase))
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }

    pub fn execute_in_advancement(
        self,
        phase: &AdvancementPhase<'_>,
    ) -> Result<
        WorthQueryPublishedApplicationResult<
            <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
            <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value,
        >,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
            >,
{
        self.with_admitted_query(phase, |application, binding, external, plan| {
            admitted::execute_admitted_query(phase, application, binding, external, plan)
        })
    }
}
