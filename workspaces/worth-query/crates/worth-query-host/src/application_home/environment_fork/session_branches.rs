//! A Session's entry to the forks of its Home.

use worth_execution::ExecutionAllocationPolicy;
use worth_foundational::facade::EnvironmentPosture;
use worth_query_declaration::facade::{
    application_program::ApplicationProgramRevision, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::{
    application_home_integration::home_product_branch,
    application_installation::WorthQueryProgramOwner as _, product::WorthQueryProductBranch,
};
use worth_store_application::{select_candidate, CandidateSelection, HomeForkEntry};

use super::dry_run::RosteredSuccessor;
use super::environments::posture_admitted;
use super::fork::{require_forker, Fork, ForkCustody};
use super::maintenance::ForkSettlement;
use super::typestate::{DryRunOnly, ForkPosture, Promotable, Sandboxed};
use super::{ForkDenial, ForkMaintenance, ForkSpec};
use crate::program::InstallableProgram;
use crate::session::WorthQueryHostSession;

/// Fork the Session's branch, and open or maintain the Home's forks.
pub struct SessionBranches<'call, 'home, P: InstallableProgram> {
    pub(in crate::application_home) session: &'call WorthQueryHostSession<'home, P::Schema, P>,
}

impl<'home, P: InstallableProgram> WorthQueryHostSession<'home, P::Schema, P> {
    pub fn branches(&self) -> SessionBranches<'_, 'home, P> {
        SessionBranches { session: self }
    }
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Fork the whole Home at the Session's branch. The work does not grow with
    /// the Home: nothing is copied until the fork writes it.
    pub fn fork_environment<Posture: ForkPosture>(
        &self,
        spec: ForkSpec<Posture>,
    ) -> Result<Fork<P, Posture, Promotable>, ForkDenial> {
        super::creation::fork_environment(self.session, spec)
    }

    /// Open a fork the Session's principal created. Its recorded posture and
    /// what may become of it never change.
    pub fn open_fork<Posture: ForkPosture>(
        &self,
        name: &str,
    ) -> Result<Fork<P, Posture, Promotable>, ForkDenial> {
        let (entry, ()) = self.admit(name, |settlement, entry| {
            let sandboxed = |posture| posture == EnvironmentPosture::Sandboxed;
            if !posture_admitted(
                sandboxed(entry.manifest.isolation.posture()),
                sandboxed(Posture::POSTURE),
            ) {
                return Err(ForkDenial::PostureMismatch);
            }
            let selected = settlement.selected_program(&entry)?;
            let target = entry.dry_run_target;
            match select_candidate(
                target.is_some(),
                target == Some(*selected.as_bytes()),
                selected == *self.session.home.runtime().owned_revision(),
            ) {
                CandidateSelection::Predecessor => Ok(()),
                CandidateSelection::Successor => Err(ForkDenial::DryRunOnly),
                CandidateSelection::Unsettled => Err(ForkDenial::MigrationUnsettled),
                // The run stopped before its one publication, so it never happened.
                CandidateSelection::VoidInterrupted => {
                    let catalog = settlement.environments.catalog();
                    Ok(catalog.void_dry_run(settlement.execution, entry.id)?)
                }
            }
        })?;
        let custody = ForkCustody::of(&self.session.home, entry)?;
        if let Some(authorization) = self.session.home.fork_authorization() {
            let graph = self.session.home.graph_runtime();
            super::authorization::install_scoped_effects(graph, &authorization);
        }
        Ok(Fork::from_parts(
            self.session.home.runtime().clone(),
            self.session.home.global().cloned(),
            custody,
            self.session.home.installed_branch_authorization(),
            self.session.home.installed_fork_authorization(),
        ))
    }

    /// Open a fork on which a dry run to `Next` happened.
    pub fn open_dry_run<Next>(
        &self,
        name: &str,
    ) -> Result<Fork<Next, Sandboxed, DryRunOnly>, ForkDenial>
    where
        P: InstallableProgram<Schema: Send + Sync> + Send + Sync + 'static,
        Next: RosteredSuccessor<P>,
    {
        let (entry, view) = self.admit(name, |settlement, entry| {
            let view = self
                .session
                .home
                .runtime()
                .rostered_view::<Next>()
                .ok_or(ForkDenial::ProgramNotRostered)?;
            let target = *view.installed_program().revision();
            let prepared = entry.dry_run_target == Some(*target.as_bytes());
            // The branch is read only for a run to this successor.
            let selected = match prepared {
                true => Some(settlement.selected_program(&entry)?),
                false => None,
            };
            let owned = self.session.home.runtime().owned_revision();
            let ran = select_candidate(
                prepared,
                selected == Some(target),
                selected.as_ref() == Some(owned),
            );
            (ran == CandidateSelection::Successor)
                .then_some(view)
                .ok_or(ForkDenial::NotDryRun)
        })?;
        let custody = ForkCustody::of(&self.session.home, entry)?;
        let installed_branch = self.session.home.installed_branch_authorization();
        let installed_fork = self.session.home.installed_fork_authorization();
        Ok(Fork::from_parts(
            view,
            self.session.home.global().cloned(),
            custody,
            installed_branch,
            installed_fork,
        ))
    }

    /// End elapsed leases and release drained forks with whole-product disclosure.
    pub fn maintain_forks(&self) -> Result<ForkMaintenance, ForkDenial> {
        use crate::application_home::branch_catalog::{BranchAbility, BranchDenial};
        let session = self.session;
        let principal = session.call_principal();
        if principal.is_expired() {
            return Err(ForkDenial::AuthenticationExpired);
        }
        let authorization = session
            .home
            .branch_authorization()
            .ok_or(ForkDenial::Origin(BranchDenial::AbilityNotDeclared(
                BranchAbility::ReadBranches,
            )))?;
        let scope = session.fresh_scope();
        self.settled_in(&scope, |settlement| {
            let request = session
                .request_as(&principal, &scope)
                .on_branch(settlement.graph.current_world());
            authorization
                .require(BranchAbility::ReadBranches, &request, settlement.phase)
                .map_err(ForkDenial::Origin)?;
            settlement.maintain()
        })
    }

    /// An open fork of the Session's principal, checked by `check`.
    fn admit<T>(
        &self,
        name: &str,
        check: impl FnOnce(&ForkSettlement<'_, P::Schema>, HomeForkEntry) -> Result<T, ForkDenial>,
    ) -> Result<(HomeForkEntry, T), ForkDenial> {
        let principal = self.session.call_principal().into_owned();
        self.settled(|settlement| {
            settlement.settle_interrupted()?;
            let catalog = settlement.environments.catalog();
            let entry = catalog.named(name)?.ok_or(ForkDenial::NotFound)?;
            require_forker(&entry.manifest, &principal)?;
            super::maintenance::require_active_lease(
                settlement.graph,
                &catalog.retention()?,
                &entry,
            )?;
            let id = entry.id;
            let admitted = check(settlement, entry)?;
            Ok((catalog.entry(id)?, admitted))
        })
    }

    fn settled<T>(
        &self,
        body: impl FnOnce(&ForkSettlement<'_, P::Schema>) -> Result<T, ForkDenial>,
    ) -> Result<T, ForkDenial> {
        self.settled_in(&self.session.fresh_scope(), body)
    }

    pub(super) fn settled_in<T>(
        &self,
        scope: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        body: impl FnOnce(&ForkSettlement<'_, P::Schema>) -> Result<T, ForkDenial>,
    ) -> Result<T, ForkDenial> {
        let session = self.session;
        let lease = session.open_lease(scope)?;
        let graph = session.home.graph_runtime();
        graph.with_funded_application_completion(
            scope,
            ExecutionAllocationPolicy::Execution(&lease),
            |phase| {
                let execution = phase.checked_execution_request_for(graph.product_runtime())?;
                body(&ForkSettlement::enter(
                    session.home.environments(),
                    graph,
                    &phase,
                    &execution,
                ))
            },
        )?
    }
}

impl<S: ApplicationSchema> ForkSettlement<'_, S> {
    /// The program the fork's branch runs now.
    pub(super) fn selected_program(
        &self,
        entry: &HomeForkEntry,
    ) -> Result<ApplicationProgramRevision, ForkDenial> {
        let branch: WorthQueryProductBranch = self
            .environments
            .working_branch(entry)
            .map(home_product_branch)
            .ok_or(ForkDenial::ForkExpired)?;
        let selected = self
            .graph
            .on_branch(branch)
            .select(self.phase)
            .map_err(ForkDenial::BranchSelection)?;
        selected
            .inspect_selected_program()
            .map(|program| *program.revision())
            .map_err(ForkDenial::SelectedProgram)
    }
}
