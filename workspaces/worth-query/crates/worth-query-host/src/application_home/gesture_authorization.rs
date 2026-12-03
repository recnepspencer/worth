//! Live authorization on the serving branch for modal workspace operations.
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase;
use worth_query_execution::facade::application_home_integration::{
    home_branch_observation, home_world_ports,
};
use worth_runtime_world::facade::WorkspaceCustodyMode;

use super::branch_catalog::{BranchAbility, BranchDenial};
use super::environment_fork::{ForkAbility, ForkDenial};
use crate::program::InstallableProgram;
use crate::session::{workspace::SessionWorkspaceDenial as Denial, WorthQueryHostSession};

pub(crate) enum GestureAction {
    Begin,
    Adopt,
}

pub(crate) fn authorize<P: InstallableProgram>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    principal: &WorthQueryAuthenticatedExternalPrincipal<P::Schema>,
    scope: &WorthQueryRequestScope,
    phase: &WorthQueryAdvancementPhase<'_>,
    action: GestureAction,
) -> Result<(), Denial> {
    let graph = session.home.graph_runtime();
    if principal.is_expired() {
        return Err(Denial::AuthenticationExpired);
    }
    if principal.confinement().is_some()
        || session.home.environments().governs(graph, session.branch())
    {
        return Err(Denial::Branch(BranchDenial::ForkConfined));
    }
    if session.branch() != graph.current_world() {
        return Err(Denial::ActiveBranchRequired);
    }
    let request = session.request_as(principal, scope);
    let branch = session.home.branch_authorization().ok_or(Denial::Branch(
        BranchDenial::AbilityNotDeclared(BranchAbility::ReadBranches),
    ))?;
    let fork =
        session
            .home
            .fork_authorization()
            .ok_or(Denial::Fork(ForkDenial::AbilityNotDeclared(
                ForkAbility::ForkEnvironment,
            )))?;
    branch
        .require(BranchAbility::ReadBranches, &request, phase)
        .map_err(Denial::Branch)?;
    match action {
        GestureAction::Begin => branch.require(BranchAbility::CreateBranch, &request, phase),
        GestureAction::Adopt => {
            branch
                .require(BranchAbility::Merge, &request, phase)
                .map_err(Denial::Branch)?;
            branch.require(BranchAbility::DeleteBranch, &request, phase)
        }
    }
    .map_err(Denial::Branch)?;
    fork.require(ForkAbility::ForkEnvironment, &request, phase)
        .map_err(Denial::Fork)?;
    let selected = home_branch_observation(graph, session.branch())
        .map_err(|cause| Denial::Branch(crate::application_home::branch_catalog::BranchDenial::Catalog(
            worth_query_execution::facade::application_home_integration::WorthQueryBranchCatalogDenial::Observation(cause),
        )))?;
    let protection = home_world_ports(graph)
        .branch_port()
        .branch_protection(selected.lifecycle_incarnation())
        .map_err(|cause| Denial::Branch(cause.into()))?;
    if protection.rules.custody_mode() == WorkspaceCustodyMode::Shared {
        return Err(Denial::SharedBranch);
    }
    if principal.is_expired() {
        return Err(Denial::AuthenticationExpired);
    }
    Ok(())
}
