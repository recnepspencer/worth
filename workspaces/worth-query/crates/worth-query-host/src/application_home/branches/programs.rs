//! Branch-local program selection and live adoption through Publication.

use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    primary_graph::{WorthQueryBranchAdoptionPublicationOutcome, WorthQueryPreparedBranchAdoption},
    product::WorthQueryProductBranch,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationProgramsRequest, WorthQueryApplicationRequestExt as _,
};

use super::HomeBranches;

impl<'home, Schema: ApplicationSchema, Program> HomeBranches<'home, Schema, Program> {
    /// Opens inspection, comparison and adoption of programs already rostered
    /// on this Home for the exact selected branch.
    pub fn programs<'principal, 'scope>(
        &self,
        branch: WorthQueryProductBranch,
        principal: &'principal WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &'scope WorthQueryRequestScope,
    ) -> WorthQueryApplicationProgramsRequest<'home, 'principal, 'scope, Schema> {
        let graph = self.home.graph_runtime();
        let programs = graph.request(principal, scope).on_branch(branch).programs();
        if self.home.environments.governs(graph, branch) {
            programs.without_adoption()
        } else {
            programs
        }
    }

    /// Publish the prepared program on its original branch. Publication
    /// rechecks authority, adoption requirements and branch currentness.
    pub fn adopt_program(
        &self,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &WorthQueryRequestScope,
        prepared: WorthQueryPreparedBranchAdoption,
    ) -> WorthQueryBranchAdoptionPublicationOutcome {
        self.programs(prepared.branch(), principal, scope)
            .publish(prepared)
    }
}
