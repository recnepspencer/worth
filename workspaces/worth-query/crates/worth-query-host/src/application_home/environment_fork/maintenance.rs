//! Ending leases, releasing drained forks, and settling interrupted ones.

use std::collections::BTreeMap;
use std::sync::{Arc, MutexGuard};

use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    application_home_integration::{home_product_branch, home_world_ports},
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    product::{WorthQueryApplicationProductBranchCloseDenial, WorthQueryProductBranchCloseDenial},
};
use worth_runtime_world::facade::{LeaseState, ProductBranchIncarnation};
use worth_store_application::{HomeForkEntry, HomeForkId, HomeForkPhase};

use super::creation::maintenance_time;
use super::environments::{origin_branch, EnvironmentForks};
use super::ForkDenial;

/// What one maintenance pass did.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ForkMaintenance {
    /// Forks whose lease ended in this pass.
    pub leases_ended: usize,
    /// Expiring forks still held by a reader or a child.
    pub draining: usize,
    /// Forks whose branches and pins were released.
    pub released: usize,
}

/// One operation's turn over the Home's forks and the World that holds them.
pub(super) struct ForkSettlement<'a, S> {
    pub(super) environments: &'a Arc<EnvironmentForks>,
    pub(super) graph: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
    pub(super) phase: &'a WorthQueryAdvancementPhase<'a>,
    pub(super) execution: &'a ExecutionRequest<'a, 'a>,
    _turn: MutexGuard<'a, ()>,
}

impl<'a, S> ForkSettlement<'a, S> {
    pub(super) fn enter(
        environments: &'a Arc<EnvironmentForks>,
        graph: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
        phase: &'a WorthQueryAdvancementPhase<'a>,
        execution: &'a ExecutionRequest<'a, 'a>,
    ) -> Self {
        Self {
            environments,
            graph,
            phase,
            execution,
            _turn: environments.lifecycle(),
        }
    }
}

type Installed = BTreeMap<String, ProductBranchIncarnation>;

impl<S: ApplicationSchema> ForkSettlement<'_, S> {
    /// Finish what a crash left between a fork's records and its branches, and
    /// bind each open fork to them. Returns why a fork could not be released
    /// yet: it stays fenced, and stops no other fork.
    pub(super) fn settle_interrupted(&self) -> Result<Option<ForkDenial>, ForkDenial> {
        let catalog = self.environments.catalog();
        let entries = catalog.entries()?;
        let open = entries
            .iter()
            .any(|entry| entry.phase != HomeForkPhase::Retired);
        if !open {
            return Ok(None);
        }
        let installed = self.installed()?;
        let mut unreleased = None;
        // A child is released before its parent, and was declared after it.
        for entry in entries.iter().rev() {
            let branch = &entry.manifest.branch;
            let held = installed
                .get(branch)
                .zip(installed.get(&origin_branch(branch)));
            match (entry.phase, held) {
                (HomeForkPhase::Retired, _) => {}
                (HomeForkPhase::Published, Some((working, origin))) => {
                    self.environments.bind(branch, *working, *origin);
                }
                (HomeForkPhase::Declared, Some((working, origin))) if entry.pin.is_some() => {
                    self.environments.bind(branch, *working, *origin);
                    catalog.publish(self.execution, entry.id)?;
                }
                _ => {
                    let released = self.retire_among(entry, &installed);
                    unreleased = unreleased.or(released.err());
                }
            }
        }
        Ok(unreleased)
    }

    /// End every lease that is over and release every fork that has drained.
    pub(super) fn maintain(&self) -> Result<ForkMaintenance, ForkDenial> {
        if let Some(unreleased) = self.settle_interrupted()? {
            return Err(unreleased);
        }
        let catalog = self.environments.catalog();
        let retention = catalog.retention()?;
        let now = maintenance_time(self.graph)?;
        let mut done = ForkMaintenance::default();
        for entry in catalog.entries()?.iter().rev() {
            let (HomeForkPhase::Published, Some(pin)) = (entry.phase, entry.pin) else {
                continue;
            };
            let over = entry
                .manifest
                .lease_ends_unix_nanos
                .is_some_and(|ends| ends <= now);
            if retention.state(pin) == LeaseState::Active {
                if !over {
                    continue;
                }
                retention.expire(pin)?;
                done.leases_ended += 1;
            }
            retention.settle_drained()?;
            if retention.state(pin) == LeaseState::Expired {
                self.retire(entry.id)?;
                done.released += 1;
            } else {
                done.draining += 1;
            }
        }
        Ok(done)
    }

    /// Fence the fork, close its branches and release its pins.
    pub(super) fn retire(&self, fork: HomeForkId) -> Result<LeaseState, ForkDenial> {
        let entry = self.environments.catalog().entry(fork)?;
        self.retire_among(&entry, &self.installed()?)
    }

    fn retire_among(
        &self,
        entry: &HomeForkEntry,
        installed: &Installed,
    ) -> Result<LeaseState, ForkDenial> {
        let catalog = self.environments.catalog();
        if entry.phase != HomeForkPhase::Retiring {
            catalog.begin_retirement(self.execution, entry.id)?;
        }
        let branch = &entry.manifest.branch;
        for name in [branch.clone(), origin_branch(branch)] {
            if let Some(occurrence) = installed.get(&name) {
                self.close(*occurrence)?;
            }
        }
        Ok(catalog.finish_retirement(self.execution, entry.id)?)
    }

    fn close(&self, occurrence: ProductBranchIncarnation) -> Result<(), ForkDenial> {
        use WorthQueryApplicationProductBranchCloseDenial as Close;
        match self
            .graph
            .on_branch(home_product_branch(occurrence))
            .close(self.phase)
        {
            Ok(_) | Err(Close::Product(WorthQueryProductBranchCloseDenial::AlreadyClosed)) => {
                Ok(())
            }
            Err(cause) => Err(ForkDenial::BranchClose(cause)),
        }
    }

    /// The open branches World holds, by name.
    pub(super) fn installed(&self) -> Result<Installed, ForkDenial> {
        let branches = home_world_ports(self.graph)
            .observation_port()
            .observe_installed_product_branches(self.execution)
            .map_err(ForkDenial::BranchInventory)?;
        Ok(branches
            .branches()
            .iter()
            .map(|branch| {
                (
                    branch.branch_identity().name().as_str().to_owned(),
                    branch.lifecycle_incarnation(),
                )
            })
            .collect())
    }
}
