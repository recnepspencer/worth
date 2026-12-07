//! The Home's forks, as its branches are governed by them.

use std::collections::{BTreeSet, HashMap};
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
    HomeBranchCustody, HomeForkCatalog, HomeForkDenial, HomeForkEntry, HomeForkId, HomeForkPhase,
};

mod overlay_store;

pub(super) use overlay_store::posture_admitted;
use overlay_store::{program_adoption_admitted, write_delta_admitted};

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
    /// Reviews, promotions and branch audit: a promotion is of a fork, so the
    /// custody that recovers it lives with the forks it outlives.
    branch_custody: Arc<HomeBranchCustody>,
    branches: RwLock<HashMap<String, GovernedBranch>>,
    /// Creating, settling and releasing forks take turns: a fork half created
    /// by one caller looks interrupted to another.
    lifecycle: Mutex<()>,
    /// Already published fork branches awaiting their first binding after open.
    unbound: Mutex<BTreeSet<HomeForkId>>,
}

/// The branch that stays where the fork of `branch` starts.
pub(in crate::application_home) fn origin_branch(branch: &str) -> String {
    format!("{branch}-origin")
}

impl EnvironmentForks {
    pub(crate) fn new(
        catalog: Arc<HomeForkCatalog>,
        branch_custody: Arc<HomeBranchCustody>,
    ) -> Arc<Self> {
        Arc::new(Self {
            catalog,
            branch_custody,
            branches: RwLock::default(),
            lifecycle: Mutex::default(),
            unbound: Mutex::default(),
        })
    }

    pub(in crate::application_home) const fn catalog(&self) -> &Arc<HomeForkCatalog> {
        &self.catalog
    }

    pub(in crate::application_home) const fn branch_custody(&self) -> &Arc<HomeBranchCustody> {
        &self.branch_custody
    }

    /// Read the recorded catalog and govern every branch it names.
    pub(crate) fn readmit(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), HomeForkDenial> {
        self.catalog.readmit(request)?;
        for entry in self.catalog.entries()? {
            self.govern(&entry)?;
            if entry.phase == HomeForkPhase::Published {
                self.unbound
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(entry.id);
            }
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
            Arc::new(entry.manifest.effects.clone()),
            entry.manifest.principals,
            Arc::from([]),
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

    /// Bind the working branch only once its full ancestry has been bound.
    pub(super) fn bind(
        &self,
        branch: &str,
        working: ProductBranchIncarnation,
    ) -> Result<(), HomeForkDenial> {
        let mut branches = self
            .branches
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let origin = branches
            .get(&origin_branch(branch))
            .ok_or(HomeForkDenial::Malformed)?;
        let mut origins = vec![origin.occurrence.ok_or(HomeForkDenial::Malformed)?];
        if let Some(parent) = &origin.source {
            let parent_origins = branches
                .get(parent)
                .ok_or(HomeForkDenial::Malformed)?
                .environment
                .origins();
            if parent_origins.is_empty() {
                return Err(HomeForkDenial::Malformed);
            }
            origins.extend_from_slice(parent_origins);
        }
        let governed = branches.get_mut(branch).ok_or(HomeForkDenial::Malformed)?;
        let environment = &governed.environment;
        governed.environment = Arc::new(GovernedEnvironment::new(
            environment.domain(),
            environment.isolation(),
            Arc::clone(environment.effects()),
            environment.principals(),
            origins.into(),
            environment.forkers().into(),
        ));
        governed.occurrence = Some(working);
        Ok(())
    }

    pub(super) fn note_branch(
        &self,
        name: &str,
        occurrence: ProductBranchIncarnation,
    ) -> Result<(), HomeForkDenial> {
        self.branches
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(name)
            .ok_or(HomeForkDenial::Malformed)?
            .occurrence = Some(occurrence);
        Ok(())
    }

    pub(super) fn bound(&self, fork: HomeForkId) {
        self.unbound
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&fork);
    }

    pub(super) fn unbound(&self) -> Vec<HomeForkId> {
        self.unbound
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .copied()
            .collect()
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

    pub(crate) fn lifecycle(&self) -> MutexGuard<'_, ()> {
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

    fn read(&self) -> RwLockReadGuard<'_, HashMap<String, GovernedBranch>> {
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

    fn admits_scoped_dispatch_contact(&self, branch: &str) -> bool {
        let Some((entry, retention)) = self
            .fork_of(branch)
            .and_then(|fork| self.catalog.entry(fork).ok())
            .zip(self.catalog.retention().ok())
        else {
            return false;
        };
        entry.phase == HomeForkPhase::Published
            && entry.pin.is_some_and(|pin| {
                retention.state(pin) == worth_runtime_world::facade::LeaseState::Active
            })
    }

    fn admits_program_adoption(&self, branch: &str, target: &[u8; 32]) -> bool {
        let branches = self.read();
        let Some(governed) = branches.get(branch) else {
            return program_adoption_admitted(false, false, false, false);
        };
        let entry = self.catalog.entry(governed.fork).ok();
        program_adoption_admitted(
            true,
            governed.is_origin,
            entry
                .as_ref()
                .is_some_and(|entry| entry.phase == HomeForkPhase::Published),
            entry.is_some_and(|entry| entry.dry_run_target.as_ref() == Some(target)),
        )
    }

    /// A declared branch is created once, from the one branch it names.
    fn admits_derivation(&self, source: &str, target: &str) -> bool {
        let branches = self.read();
        let source_branch = branches.get(source);
        let Some(governed) = branches.get(target) else {
            return write_delta_admitted(source_branch.is_some(), false, false, false);
        };
        let from = source_branch.map(|_| source);
        write_delta_admitted(
            source_branch.is_some(),
            true,
            governed.source.as_deref() == from,
            self.is_declared(governed.fork),
        )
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
