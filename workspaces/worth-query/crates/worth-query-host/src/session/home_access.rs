//! What a session reaches its Home through: the installed runtime and the
//! Home's owned-handle registry, borrowed from a Home or from an owned
//! session's runtime hold for the length of one call.
use std::sync::Arc;

use worth_query_execution::facade::{
    application_installation::{GlobalQueryApplication, WorthQueryProgramApplicationRuntime},
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
};

use super::auto_key::AutoKeyClaims;
use crate::application_home::branch_catalog::BranchAuthorization;
use crate::application_home::diagnostics::TransactionTapRegistry;
use crate::application_home::environment_fork::{EnvironmentForks, ForkAuthorization};
use crate::application_home::owned_holds::OwnedRuntimeHolds;
use crate::application_home::WorthQueryApplicationHome;
use crate::background::commit_watch::CommitWatchRegistry;

pub(crate) struct SessionHome<'home, Schema, Program> {
    runtime: &'home WorthQueryProgramApplicationRuntime<Schema, Program>,
    global: Option<&'home Arc<GlobalQueryApplication<Schema>>>,
    holds: &'home Arc<OwnedRuntimeHolds>,
    commit_watch: &'home Arc<CommitWatchRegistry>,
    transaction_taps: &'home Arc<TransactionTapRegistry>,
    auto_key_claims: &'home Arc<AutoKeyClaims>,
    environments: &'home Arc<EnvironmentForks>,
    home: Option<&'home WorthQueryApplicationHome<Schema, Program>>,
    installed_branch_authorization: Option<&'home Arc<BranchAuthorization<Schema>>>,
    installed_fork_authorization: Option<&'home Arc<ForkAuthorization<Schema>>>,
}

impl<Schema, Program> Clone for SessionHome<'_, Schema, Program> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Schema, Program> Copy for SessionHome<'_, Schema, Program> {}

impl<'home, Schema, Program> SessionHome<'home, Schema, Program> {
    pub(crate) fn of_home(home: &'home WorthQueryApplicationHome<Schema, Program>) -> Self {
        Self {
            runtime: home.runtime(),
            global: home.global.as_ref(),
            holds: &home.owned,
            commit_watch: &home.commit_watch,
            transaction_taps: &home.transaction_taps,
            auto_key_claims: &home.auto_key_claims,
            environments: &home.environments,
            home: Some(home),
            installed_branch_authorization: home.branch_authorization.as_ref(),
            installed_fork_authorization: home.fork_authorization.as_ref(),
        }
    }

    /// One call of an owned session over the runtime clone it holds.
    pub(crate) const fn of_runtime(
        runtime: &'home WorthQueryProgramApplicationRuntime<Schema, Program>,
        global: Option<&'home Arc<GlobalQueryApplication<Schema>>>,
        holds: &'home Arc<OwnedRuntimeHolds>,
        commit_watch: &'home Arc<CommitWatchRegistry>,
        transaction_taps: &'home Arc<TransactionTapRegistry>,
        auto_key_claims: &'home Arc<AutoKeyClaims>,
        environments: &'home Arc<EnvironmentForks>,
        installed_branch_authorization: Option<&'home Arc<BranchAuthorization<Schema>>>,
        installed_fork_authorization: Option<&'home Arc<ForkAuthorization<Schema>>>,
    ) -> Self {
        Self {
            runtime,
            global,
            holds,
            commit_watch,
            transaction_taps,
            auto_key_claims,
            environments,
            home: None,
            installed_branch_authorization,
            installed_fork_authorization,
        }
    }

    /// The abilities the Home's configuration installed for its branches, if any.
    pub(crate) fn installed_branch_authorization(
        &self,
    ) -> Option<Arc<BranchAuthorization<Schema>>> {
        self.installed_branch_authorization.cloned()
    }

    /// The abilities the Home's configuration installed for its forks, if any.
    pub(crate) fn installed_fork_authorization(&self) -> Option<Arc<ForkAuthorization<Schema>>> {
        self.installed_fork_authorization.cloned()
    }

    pub(crate) const fn runtime(
        &self,
    ) -> &'home WorthQueryProgramApplicationRuntime<Schema, Program> {
        self.runtime
    }

    pub(crate) const fn global(&self) -> Option<&'home Arc<GlobalQueryApplication<Schema>>> {
        self.global
    }

    pub(crate) fn graph_runtime(&self) -> &'home WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        self.runtime.runtime()
    }

    pub(crate) const fn holds(&self) -> &'home Arc<OwnedRuntimeHolds> {
        self.holds
    }

    pub(crate) const fn commit_watch(&self) -> &'home Arc<CommitWatchRegistry> {
        self.commit_watch
    }

    pub(crate) const fn transaction_taps(&self) -> &'home Arc<TransactionTapRegistry> {
        self.transaction_taps
    }

    pub(crate) const fn auto_key_claims(&self) -> &'home Arc<AutoKeyClaims> {
        self.auto_key_claims
    }

    pub(crate) const fn environments(&self) -> &'home Arc<EnvironmentForks> {
        self.environments
    }

    pub(crate) const fn home(&self) -> Option<&'home WorthQueryApplicationHome<Schema, Program>> {
        self.home
    }
}

impl<Schema, Program> SessionHome<'_, Schema, Program>
where
    Program: crate::InstallableProgram<Schema = Schema>,
{
    /// The abilities that govern the Home's branches and tags: those its
    /// configuration installed, or else its program's.
    pub(crate) fn branch_authorization(&self) -> Option<Arc<BranchAuthorization<Schema>>> {
        self.installed_branch_authorization()
            .or_else(|| Program::branch_authorization().map(Arc::new))
    }

    /// The abilities that govern the Home's environment forks: those its
    /// configuration installed, or else its program's.
    pub(crate) fn fork_authorization(&self) -> Option<Arc<ForkAuthorization<Schema>>> {
        self.installed_fork_authorization()
            .or_else(|| Program::fork_authorization().map(Arc::new))
    }
}
