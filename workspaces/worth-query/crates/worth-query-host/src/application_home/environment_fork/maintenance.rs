//! Ending leases, releasing drained forks, and settling interrupted ones.

use std::collections::BTreeMap;
use std::sync::{Arc, MutexGuard};

use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    application_home_integration::{
        home_branch_observation, home_product_branch, home_world_ports,
        lock_branch_obligation_fence,
    },
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    product::{WorthQueryApplicationProductBranchCloseDenial, WorthQueryProductBranchCloseDenial},
};
use worth_runtime_world::facade::{LeaseState, ProductBranchIncarnation};
use worth_store_application::{HomeForkEntry, HomeForkId, HomeForkPhase};

use super::creation::maintenance_time;
use super::environments::{origin_branch, EnvironmentForks};
use super::ForkDenial;
use worth_query_execution::facade::application_home_integration::EnvironmentGovernance as _;

/// What one maintenance pass did.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ForkMaintenance {
    /// Forks whose lease ended in this pass.
    pub leases_ended: usize,
    /// Ended forks still held by a reader, a child, or unfinished Query work.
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
        let mut unsettled = catalog.unsettled_forks(self.execution)?;
        unsettled.extend(self.environments.unbound());
        if unsettled.is_empty() {
            return Ok(None);
        }
        unsettled.sort_unstable();
        unsettled.dedup();
        let installed = self.installed()?;
        let mut retire = Vec::new();
        // Catalog IDs follow declaration order, so bind parents first.
        for fork in unsettled {
            let entry = catalog.entry(fork)?;
            let branch = &entry.manifest.branch;
            if self.environments.environment(branch).is_none() {
                self.environments.govern(&entry)?;
            }
            let origin_name = origin_branch(branch);
            let held = installed.get(branch).zip(installed.get(&origin_name));
            match (entry.phase, held) {
                (HomeForkPhase::Retired, _) => self.environments.bound(fork),
                (HomeForkPhase::Published | HomeForkPhase::Declared, Some((working, origin)))
                    if entry.pin.is_some() =>
                {
                    self.environments.note_branch(&origin_name, *origin)?;
                    self.environments.bind(branch, *working)?;
                    if entry.phase == HomeForkPhase::Declared {
                        catalog.publish(self.execution, fork)?;
                    }
                    self.environments.bound(fork);
                }
                _ => retire.push(entry),
            }
        }
        let mut unreleased = None;
        for entry in retire.iter().rev() {
            unreleased = unreleased.or(self.retire_among(entry, &installed).err());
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
                match self.retire(entry.id) {
                    Ok(_) => done.released += 1,
                    Err(ForkDenial::BranchClose(
                        WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled,
                    )) => done.draining += 1,
                    Err(cause) => return Err(cause),
                }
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
        let branch = &entry.manifest.branch;
        if entry.phase != HomeForkPhase::Retiring {
            let custody = installed
                .get(branch)
                .map(|occurrence| {
                    let head =
                        home_branch_observation(self.graph, home_product_branch(*occurrence))
                            .map_err(ForkDenial::BranchObservation)?;
                    lock_branch_obligation_fence(self.graph, &head, self.execution).map_err(|_| {
                        ForkDenial::BranchClose(
                            WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled,
                        )
                    })
                })
                .transpose()?;
            catalog.begin_retirement(self.execution, entry.id)?;
            if let Some(custody) = custody {
                custody.record_retirement();
            }
        }
        for name in [branch.clone(), origin_branch(branch)] {
            if let Some(occurrence) = installed.get(&name) {
                self.close(*occurrence)?;
            }
        }
        let state = catalog.finish_retirement(self.execution, entry.id)?;
        if state == LeaseState::Expired {
            self.environments.bound(entry.id);
        }
        Ok(state)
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

/// Fence an elapsed lease before admitting any new use of the fork.
pub(super) fn require_active_lease<S: ApplicationSchema>(
    graph: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    retention: &worth_store_application::HomeForkRetention,
    entry: &HomeForkEntry,
) -> Result<worth_runtime_world::facade::PinId, ForkDenial> {
    let (HomeForkPhase::Published, Some(pin)) = (entry.phase, entry.pin) else {
        return Err(ForkDenial::ForkExpired);
    };
    if let Some(ends) = entry.manifest.lease_ends_unix_nanos {
        if ends <= maintenance_time(graph)? {
            retention.expire(pin)?;
            return Err(ForkDenial::ForkExpired);
        }
    }
    if retention.state(pin) != LeaseState::Active {
        return Err(ForkDenial::ForkExpired);
    }
    Ok(pin)
}
