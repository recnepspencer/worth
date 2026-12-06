use super::mutation::WorthQueryApplicationMutationRequest;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_operation::ApplicationMutationIntent;
use worth_query_declaration::facade::application_query::ApplicationQueryIntent;
use worth_query_installation::facade::ApplicationSchema;

use super::{
    WorthQueryApplicationOutputDemandRequest, WorthQueryApplicationProgramsRequest,
    WorthQueryApplicationQueryRequest, WorthQueryOperationBuilder,
};
use worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

mod authority_inventory;
mod branch_set;
mod capability_eligibility;
mod current_read;
mod eligibility;
mod inspection;
mod reading;
mod resources;
mod workflow_history;
mod workflow_pages;
mod workflow_read;
mod workflow_subscription;
pub use workflow_read::WorthQueryWorkflowObservationDenial;
mod output_currentness;
pub(in crate::application_entry) mod program_outputs;
pub use branch_set::WorthQueryApplicationBranchSetRequest;
pub use current_read::WorthQueryApplicationReadObservationDenial;
pub use output_currentness::WorthQueryOutputCurrentnessDenial;

/// Borrowed ordinary-request context. Construction selects no World state and
/// resolves no application principal.
pub struct WorthQueryApplicationRequest<'application, 'principal, 'scope, Schema> {
    pub(super) application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    pub(super) principal: &'principal WorthQueryAuthenticatedExternalPrincipal<Schema>,
    pub(super) scope: &'scope WorthQueryRequestScope,
    pub(super) branch: worth_query_execution::facade::product::WorthQueryProductBranch,
}

/// A request pinned to one retained read observation, from `at`, `at_commit` or
/// `at_approved_elevation`. Its queries and demands read that observation.
pub struct WorthQueryApplicationRetainedRequest<'application, 'principal, 'scope, Schema> {
    application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    principal: &'principal WorthQueryAuthenticatedExternalPrincipal<Schema>,
    scope: &'scope WorthQueryRequestScope,
    branch: worth_query_execution::facade::product::WorthQueryProductBranch,
    observation: std::sync::Arc<
        worth_query_execution::facade::primary_graph::WorthQueryApplicationReadObservation,
    >,
}

/// Why a retained request could not be pinned. `CommitUnavailable` means the commit is not
/// in the branch history within the work bound.
#[derive(Debug)]
pub enum WorthQueryApplicationHistorySelectionDenial {
    ProductSelection(
        worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial,
    ),
    CommitUnavailable,
    OriginalPublicationAncestry(
        worth_runtime_world::facade::RuntimeWorldServiceDenial<
            worth_runtime_world::facade::ProductBranchAncestorSelectionDenial,
        >,
    ),
}

/// Starts an application request. `request` binds a principal and scope to the runtime's
/// current world.
pub trait WorthQueryApplicationRequestExt<Schema>
where
    Schema: ApplicationSchema,
{
    fn request<'application, 'principal, 'scope>(
        &'application self,
        principal: &'principal WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &'scope WorthQueryRequestScope,
    ) -> WorthQueryApplicationRequest<'application, 'principal, 'scope, Schema>;
}

impl<Schema> WorthQueryApplicationRequestExt<Schema>
    for WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    fn request<'application, 'principal, 'scope>(
        &'application self,
        principal: &'principal WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &'scope WorthQueryRequestScope,
    ) -> WorthQueryApplicationRequest<'application, 'principal, 'scope, Schema> {
        WorthQueryApplicationRequest {
            application: self,
            principal,
            scope,
            branch: self.current_world(),
        }
    }
}

impl<'application, 'principal, 'scope, Schema>
    WorthQueryApplicationRequest<'application, 'principal, 'scope, Schema>
where
    Schema: ApplicationSchema,
{
    /// Targets all operations built from this request at one exact World product occurrence.
    pub fn on_branch(
        mut self,
        branch: worth_query_execution::facade::product::WorthQueryProductBranch,
    ) -> Self {
        self.branch = branch;
        self
    }

    pub fn query<Intent>(
        &self,
        intent: Intent,
    ) -> WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent>
    where
        Intent: ApplicationQueryIntent<Schema>,
    {
        WorthQueryApplicationQueryRequest::new(self, None, intent)
    }

    pub fn query_with_context<Intent>(
        &self,
        intent: Intent,
    ) -> WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent>
    where
        Intent: ApplicationQueryIntent<Schema>,
    {
        self.query(intent).retain_expression_context()
    }

    pub fn mutate<Intent>(
        &self,
        intent: Intent,
    ) -> WorthQueryOperationBuilder<'application, 'principal, 'scope, Schema, Intent>
    where
        Intent: ApplicationMutationIntent<Schema>,
    {
        WorthQueryOperationBuilder {
            native: WorthQueryApplicationMutationRequest::new(
                self.application,
                self.principal,
                self.scope,
                self.branch,
                intent,
            ),
        }
    }

    /// Select deliberate native mutation and fixed-output control.
    pub fn advanced(
        &self,
    ) -> super::advanced::WorthQueryAdvancedApplicationRequest<
        'application,
        'principal,
        'scope,
        Schema,
    > {
        super::advanced::WorthQueryAdvancedApplicationRequest {
            request: Self {
                application: self.application,
                principal: self.principal,
                scope: self.scope,
                branch: self.branch,
            },
        }
    }

    pub fn demand<Demand>(
        &self,
        demand: Demand,
    ) -> WorthQueryApplicationOutputDemandRequest<'application, 'principal, 'scope, Schema, Demand>
    where
        Demand: worth_query_execution::facade::application_contribution::WorthQueryApplicationOutputDemand<Schema>,
{
        WorthQueryApplicationOutputDemandRequest::new(self, None, demand)
    }

    /// Enters branch-local application-program inspection and adoption.
    pub fn programs(
        &self,
    ) -> WorthQueryApplicationProgramsRequest<'application, 'principal, 'scope, Schema> {
        WorthQueryApplicationProgramsRequest::new(
            self.application,
            self.principal,
            self.scope,
            self.branch,
        )
    }

    pub fn at(
        &self,
        observation: &super::WorthQueryApplicationReadObservation,
    ) -> WorthQueryApplicationRetainedRequest<'application, 'principal, 'scope, Schema> {
        WorthQueryApplicationRetainedRequest {
            application: self.application,
            principal: self.principal,
            scope: self.scope,
            branch: self.branch,
            observation: std::sync::Arc::clone(&observation.retained),
        }
    }

    pub fn retain_read(
        &self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
    ) -> Result<
        super::WorthQueryApplicationReadObservation,
        worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial,
    > {
        let selected = self.application.on_branch(self.branch).select(phase)?;
        Ok(super::WorthQueryApplicationReadObservation::new(
            selected.retain_application_read(),
        ))
    }
}

impl<'application, 'principal, 'scope, Schema>
    WorthQueryApplicationRetainedRequest<'application, 'principal, 'scope, Schema>
where
    Schema: ApplicationSchema,
{
    /// The pinned read basis itself, for a caller that keeps reading at this
    /// exact commit after the request's scope ends. It carries no authority:
    /// every later read through `at(..)` admits its own principal afresh.
    pub fn retained_observation(&self) -> super::WorthQueryApplicationReadObservation {
        super::WorthQueryApplicationReadObservation::new(std::sync::Arc::clone(&self.observation))
    }

    /// The same runtime, principal, scope and branch, unpinned, for native owner affinity.
    pub(in crate::application_entry) fn base_request(
        &self,
    ) -> WorthQueryApplicationRequest<'application, 'principal, 'scope, Schema> {
        WorthQueryApplicationRequest {
            application: self.application,
            principal: self.principal,
            scope: self.scope,
            branch: self.branch,
        }
    }

    /// Reads independently scoped intents at this same observation, publishing
    /// only a complete ordered batch. Duplicate scopes are independently billed.
    pub fn query_batch<Intent>(
        &self,
        intents: Vec<Intent>,
    ) -> super::WorthQueryApplicationQueryBatchRequest<
        'application,
        'principal,
        'scope,
        Schema,
        Intent,
    >
    where
        Intent: ApplicationQueryIntent<Schema>,
    {
        super::WorthQueryApplicationQueryBatchRequest::new(
            self.application,
            self.principal,
            self.scope,
            self.branch,
            std::sync::Arc::clone(&self.observation),
            intents,
        )
    }

    pub fn query<Intent>(
        &self,
        intent: Intent,
    ) -> WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent>
    where
        Intent: ApplicationQueryIntent<Schema>,
    {
        WorthQueryApplicationQueryRequest::new(
            &self.base_request(),
            Some(std::sync::Arc::clone(&self.observation)),
            intent,
        )
    }

    pub fn demand<Demand>(
        &self,
        demand: Demand,
    ) -> WorthQueryApplicationOutputDemandRequest<'application, 'principal, 'scope, Schema, Demand>
    where
        Demand: worth_query_execution::facade::application_contribution::WorthQueryApplicationOutputDemand<Schema>,
{
        WorthQueryApplicationOutputDemandRequest::new(
            &self.base_request(),
            Some(std::sync::Arc::clone(&self.observation)),
            demand,
        )
    }
}

mod discovery_currentness;

mod history_selection;
mod read_access;
pub use read_access::WorthQueryGovernedReadAccess;
#[cfg(test)]
#[path = "request_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

#[cfg(test)]
fn collect_owned_inline_type_sizes(census: &mut crate::inline_type_sizes::Census) {
    {
        let mut owner = census.owner::<WorthQueryApplicationRequest<'static, 'static, 'static, ()>>("workspaces/worth-query/crates/worth-query-publication/src/application_entry/request.rs", "WorthQueryApplicationRequest", 128 * 1024);
        owner.field::<&'static WorthQueryPrimaryGraphApplicationRuntime<()>>("application");
        owner.field::<&'static WorthQueryAuthenticatedExternalPrincipal<()>>("principal");
        owner.field::<&'static WorthQueryRequestScope>("scope");
        owner.field::<worth_query_execution::facade::product::WorthQueryProductBranch>("branch");
    }
    program_outputs::inline_type_budget::collect(census);
}

worth_query_admission::query_denial_report!(
    WorthQueryApplicationHistorySelectionDenial, "query.request.history_selection", "The application history could not be selected.",
    match {
        Self::ProductSelection(cause) => (from cause),
        Self::CommitUnavailable => (NotFound),
        Self::OriginalPublicationAncestry(cause) => (from cause),
    }
);
