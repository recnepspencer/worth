//! The Home's forks, as its branches are governed by them.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard};

use serde::de::{value::Error as ValueError, IntoDeserializer};
use serde::Deserialize;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution::facade::application_home_integration::{
    home_branch_observation, EnvironmentGovernance, GovernedEnvironment,
};
use worth_query_execution::facade::{
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime, product::WorthQueryProductBranch,
};
use worth_runtime_world::facade::ProductBranchIncarnation;
use worth_store_application::{
    HomeForkCatalog, HomeForkDenial, HomeForkEntry, HomeForkId, HomeForkPhase,
};

/// One branch a fork owns.
#[derive(Clone, Debug)]
struct GovernedBranch {
    fork: HomeForkId,
    environment: Arc<GovernedEnvironment>,
    /// The branch this one is created from; `None` is a branch no fork owns.
    source: Option<String>,
    /// The branch that stays at the fork's origin. Nobody acts on it.
    is_origin: bool,
    /// Which branch of this name it is, once World holds it.
    occurrence: Option<ProductBranchIncarnation>,
}

/// The one catalog of a Home, and what it says about each branch by name.
#[derive(Debug)]
pub(crate) struct EnvironmentForks {
    catalog: Arc<HomeForkCatalog>,
    branches: RwLock<BTreeMap<String, GovernedBranch>>,
    /// Creating, settling and releasing forks take turns: a fork half created
    /// by one caller looks interrupted to another.
    lifecycle: Mutex<()>,
}

/// The branch that stays where the fork of `branch` starts.
pub(super) fn origin_branch(branch: &str) -> String {
    format!("{branch}-origin")
}

impl EnvironmentForks {
    pub(crate) fn new(catalog: Arc<HomeForkCatalog>) -> Arc<Self> {
        Arc::new(Self {
            catalog,
            branches: RwLock::default(),
            lifecycle: Mutex::default(),
        })
    }

    pub(super) const fn catalog(&self) -> &Arc<HomeForkCatalog> {
        &self.catalog
    }

    /// Read the recorded catalog and govern every branch it names.
    pub(crate) fn readmit(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), HomeForkDenial> {
        self.catalog.readmit(request)?;
        for entry in self.catalog.entries()? {
            self.govern(&entry)?;
        }
        Ok(())
    }

    /// Govern a declared fork's branches from here on. They need not exist.
    pub(super) fn govern(&self, entry: &HomeForkEntry) -> Result<(), HomeForkDenial> {
        let branch = entry.manifest.branch.clone();
        let parent = match entry.manifest.parent {
            None => None,
            Some(parent) => Some(self.catalog.entry(parent)?.manifest.branch.clone()),
        };
        let mut forkers = vec![forker_identity(entry)?];
        if let Some(parent) = &parent {
            forkers.extend(
                self.environment(parent)
                    .ok_or(HomeForkDenial::Malformed)?
                    .forkers()
                    .iter()
                    .cloned(),
            );
        }
        let environment = Arc::new(GovernedEnvironment::new(
            entry.manifest.domain,
            entry.manifest.isolation,
            entry.manifest.principals,
            None,
            forkers.into(),
        ));
        let origin = origin_branch(&branch);
        let governed = |source, is_origin| GovernedBranch {
            fork: entry.id,
            environment: Arc::clone(&environment),
            source,
            is_origin,
            occurrence: None,
        };
        let mut branches = self
            .branches
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        branches.insert(branch, governed(Some(origin.clone()), false));
        branches.insert(origin, governed(parent, true));
        Ok(())
    }

    /// Name the branches that hold the fork and its origin, once they exist.
    pub(super) fn bind(
        &self,
        branch: &str,
        working: ProductBranchIncarnation,
        origin: ProductBranchIncarnation,
    ) {
        let mut branches = self
            .branches
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(governed) = branches.get_mut(&origin_branch(branch)) {
            governed.occurrence = Some(origin);
        }
        // Only the working branch learns its origin: without one, the ceiling
        // refuses everyone on the origin branch itself.
        if let Some(governed) = branches.get_mut(branch) {
            let environment = &governed.environment;
            governed.environment = Arc::new(GovernedEnvironment::new(
                environment.domain(),
                environment.isolation(),
                environment.principals(),
                Some(origin),
                environment.forkers().into(),
            ));
            governed.occurrence = Some(working);
        }
    }

    /// Whether a fork owns this branch.
    pub(crate) fn governs<S>(
        &self,
        graph: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        branch: WorthQueryProductBranch,
    ) -> bool {
        home_branch_observation(graph, branch).is_ok_and(|observed| {
            self.read()
                .contains_key(observed.branch_identity().name().as_str())
        })
    }

    /// The branch a fork's work happens on, once it is bound.
    pub(super) fn working_branch(&self, entry: &HomeForkEntry) -> Option<ProductBranchIncarnation> {
        self.read().get(&entry.manifest.branch)?.occurrence
    }

    pub(super) fn lifecycle(&self) -> MutexGuard<'_, ()> {
        self.lifecycle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The fork whose working branch this is.
    pub(super) fn fork_of(&self, branch: &str) -> Option<HomeForkId> {
        let branches = self.read();
        let governed = branches.get(branch)?;
        (!governed.is_origin).then_some(governed.fork)
    }

    fn read(&self) -> RwLockReadGuard<'_, BTreeMap<String, GovernedBranch>> {
        self.branches.read().unwrap_or_else(PoisonError::into_inner)
    }
}

fn forker_identity(
    entry: &HomeForkEntry,
) -> Result<WorthQueryExternalPrincipalIdentity, HomeForkDenial> {
    let forker = &entry.manifest.forker;
    let parts = vec![forker.issuer().to_owned(), forker.subject().to_owned()];
    let parts: serde::de::value::SeqDeserializer<_, ValueError> = parts.into_deserializer();
    WorthQueryExternalPrincipalIdentity::deserialize(parts).map_err(|_| HomeForkDenial::Malformed)
}

impl EnvironmentGovernance for EnvironmentForks {
    fn environment(&self, branch: &str) -> Option<Arc<GovernedEnvironment>> {
        self.read()
            .get(branch)
            .map(|governed| Arc::clone(&governed.environment))
    }

    fn clock_unix_nanos(&self, branch: &str) -> Option<u64> {
        let fork = self.fork_of(branch)?;
        self.catalog.entry(fork).ok()?.clock_unix_nanos
    }

    /// A declared branch is created once, from the one branch it names.
    fn admits_derivation(&self, source: &str, target: &str) -> bool {
        let branches = self.read();
        match (branches.get(source), branches.get(target)) {
            (None, None) => true,
            (Some(_), None) => false,
            (source_branch, Some(target)) => {
                let from = source_branch.map(|_| source);
                target.source.as_deref() == from && self.is_declared(target.fork)
            }
        }
    }
}

impl EnvironmentForks {
    /// Only a fork being created has branches still to create.
    fn is_declared(&self, fork: HomeForkId) -> bool {
        self.catalog
            .entry(fork)
            .is_ok_and(|entry| entry.phase == HomeForkPhase::Declared)
    }
}
