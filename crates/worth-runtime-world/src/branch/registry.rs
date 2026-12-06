mod close_order;
mod observation_inventory;
pub(crate) use close_order::PendingProductHeadClose;
mod installation;
#[cfg(test)]
pub(crate) mod installation_unwind;
mod installed_entries;
mod reservation;
mod retirement;
mod served_roots;
pub(crate) use installation::ProductBranchInstallationWitness;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::identity::{ProductBranchIdentity, ProductBranchIncarnation, RuntimeWorldOwnerIdentity};

use super::{
    ProductBranchName, ProductBranchObservation, ProductBranchReferenceCell,
    ProductBranchReferenceSnapshot,
};

pub(crate) use reservation::{
    ProductBranchRegistryReservation, ProductBranchSourceInstallDenial,
    ProductBranchSourceInstallFailure,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProductBranchRegistryDenial {
    ForeignOwner,
    CapacityExhausted,
    AlreadyInstalled,
    ReservationMissing,
    IdentityMismatch,
    NameAlreadyReserved,
    NameAlreadyInstalled,
    BranchAlreadyInstalled,
    LifecycleAlreadyInstalled,
    AlreadyRetired,
    Protection(super::BranchProtectionDenial),
}

#[derive(Debug)]
struct ProductBranchRegistryState {
    owner: RuntimeWorldOwnerIdentity,
    maximum_branches: Option<usize>,
    reserved_branches: usize,
    reserved_names: HashSet<String>,
    /// Keyed by the owner-plus-normalized-name identity, so the installed name
    /// index and the branch index are one map rather than two authorities.
    entries: installed_entries::InstalledProductBranches,
    /// Secondary occurrence index. The branch entry remains the sole head
    /// authority; this index only resolves a copyable owner-issued occurrence
    /// token to that entry.
    lifecycles: HashMap<ProductBranchIncarnation, ProductBranchIdentity>,
}

#[derive(Debug)]
struct ProductBranchRegistryEntry {
    lifecycle: ProductBranchIncarnation,
    cell: ProductBranchReferenceCell,
    /// The exact source commit selected when this occurrence was installed.
    /// Retirement reclaims only descendants of this boundary. Root has no
    /// branch-local source boundary and is left to owner close.
    retirement_boundary: Option<crate::identity::CompositeCommitIdentity>,
}

/// The only managed owner registry for Runtime World product branches.
///
/// The registry owns only product-reference cells and the name, incarnation,
/// and root indexes over them. It keeps no copy of a head: the cell is the
/// one authority for what a branch carries, and exact reuse resolves the
/// commit from the observation a cell issued. It never owns a component
/// branch and never calls a component owner while its mutex is held.
#[derive(Debug, Clone)]
pub(crate) struct ProductBranchRegistry {
    state: Arc<Mutex<ProductBranchRegistryState>>,
    /// Every branch an adoption has selected as root. A gesture
    /// fork outside this set was never settled.
    served_roots: served_roots::ServedRoots,
    /// The serving root and the current revision of each installed reference.
    revisions: Arc<super::ReferenceRevisions>,
    operation_control: crate::lifecycle::RuntimeWorldOperationControlForTest,
    pub(crate) root_movement: Arc<Mutex<()>>,
    pub(crate) root_recovery_required: Arc<std::sync::atomic::AtomicBool>,
}

impl ProductBranchRegistry {
    pub(crate) fn new(
        owner: RuntimeWorldOwnerIdentity,
        maximum_branches: crate::budget::RuntimeWorldBudgetLimit,
    ) -> Self {
        Self {
            state: Arc::new(Mutex::new(ProductBranchRegistryState {
                owner,
                maximum_branches: maximum_branches.get(),
                reserved_branches: 0,
                reserved_names: HashSet::new(),
                entries: installed_entries::InstalledProductBranches::default(),
                lifecycles: HashMap::new(),
            })),
            served_roots: Arc::default(),
            revisions: Arc::default(),
            operation_control: crate::lifecycle::RuntimeWorldOperationControlForTest::default(),
            root_movement: Arc::default(),
            root_recovery_required: Arc::default(),
        }
    }

    pub(crate) fn with_operation_control(
        mut self,
        operation_control: crate::lifecycle::RuntimeWorldOperationControlForTest,
    ) -> Self {
        self.operation_control = operation_control;
        self
    }

    pub(crate) fn reserve_root(
        &self,
        owner: RuntimeWorldOwnerIdentity,
    ) -> Result<ProductBranchRegistryReservation, ProductBranchRegistryDenial> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if owner != state.owner {
            return Err(ProductBranchRegistryDenial::ForeignOwner);
        }
        if self.root_occurrence().is_some() {
            return Err(ProductBranchRegistryDenial::AlreadyInstalled);
        }
        reservation::reserve_slot(&mut state)?;
        Ok(ProductBranchRegistryReservation::root(self.clone(), owner))
    }

    pub(crate) fn reserve_branch(
        &self,
        owner: RuntimeWorldOwnerIdentity,
        name: ProductBranchName,
    ) -> Result<ProductBranchRegistryReservation, ProductBranchRegistryDenial> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if owner != state.owner {
            return Err(ProductBranchRegistryDenial::ForeignOwner);
        }
        if state
            .entries
            .contains_key(&ProductBranchIdentity::issued(owner, name.clone()))
        {
            return Err(ProductBranchRegistryDenial::NameAlreadyInstalled);
        }
        if !state.reserved_names.insert(name.as_str().to_owned()) {
            return Err(ProductBranchRegistryDenial::NameAlreadyReserved);
        }
        if let Err(denial) = reservation::reserve_slot(&mut state) {
            state.reserved_names.remove(name.as_str());
            return Err(denial);
        }
        Ok(ProductBranchRegistryReservation::named(
            self.clone(),
            owner,
            name,
        ))
    }

    pub(crate) fn root_occurrence(&self) -> Option<ProductBranchIncarnation> {
        self.revisions.root_occurrence()
    }

    pub(crate) fn root_cell(&self) -> Option<ProductBranchReferenceCell> {
        self.root_occurrence()
            .and_then(|occurrence| self.branch_cell_by_lifecycle(occurrence))
    }

    pub(crate) fn install_root(
        &self,
        occurrence: ProductBranchIncarnation,
        adopted: bool,
        workspace_predecessor: Option<(ProductBranchIncarnation, u64)>,
        observed_commit: Option<u64>,
    ) {
        if adopted {
            self.mark_served_root(occurrence);
        }
        self.revisions
            .install_root(occurrence, adopted, workspace_predecessor);
        if let Some(commit) = observed_commit {
            self.operation_control.root_installed_for_test(commit);
        }
    }

    pub(crate) fn continues_workspace_publication(
        &self,
        receiver: ProductBranchIncarnation,
        source: ProductBranchIncarnation,
        source_generation: u64,
    ) -> bool {
        if source.owner_identity() != receiver.owner_identity() {
            return false;
        }
        if self
            .revisions
            .continues_workspace_publication(receiver, source, source_generation)
        {
            return true;
        }
        let Some(cell) = self.branch_cell_by_lifecycle(receiver) else {
            return false;
        };
        let super::ProductBranchPurpose::WorkspaceGesture { parent_ordinal } = cell.purpose()
        else {
            return false;
        };
        if cell.is_retired_or_retiring() || self.served_as_root(receiver) {
            return false;
        }
        if source.ordinal() == parent_ordinal {
            // Creation starts the fork one reference generation above its exact source.
            return source_generation < cell.initial_generation().get();
        }
        self.revisions.continues_workspace_fork_publication(
            parent_ordinal,
            source,
            source_generation,
        )
    }

    pub(crate) fn set_root_moving(&self, moving: bool) {
        self.revisions.set_root_moving(moving);
    }

    pub(crate) fn is_fork_of(
        &self,
        candidate: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entries
            .get(candidate.branch_identity())
            .is_some_and(|entry| {
                entry.lifecycle == candidate.lifecycle_incarnation()
                    && entry.retirement_boundary.as_ref()
                        == Some(source.snapshot().selected_commit())
            })
    }

    pub(crate) fn is_adopted_root(&self, occurrence: ProductBranchIncarnation) -> bool {
        self.revisions.is_adopted_root(occurrence)
    }

    pub(crate) fn branch_cell(
        &self,
        branch: &ProductBranchIdentity,
    ) -> Option<ProductBranchReferenceCell> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .get(branch)
            .map(|entry| entry.cell.clone())
    }

    pub(crate) fn branch_cell_by_lifecycle(
        &self,
        lifecycle: ProductBranchIncarnation,
    ) -> Option<ProductBranchReferenceCell> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let branch = state.lifecycles.get(&lifecycle)?;
        state.entries.get(branch).map(|entry| entry.cell.clone())
    }

    pub(crate) fn is_primary(&self, lifecycle: ProductBranchIncarnation) -> bool {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .lifecycles
            .get(&lifecycle)
            .and_then(|branch| state.entries.get(branch))
            .is_some_and(|entry| entry.retirement_boundary.is_none())
    }

    #[cfg(test)]
    pub(crate) fn branch_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .len()
    }

    #[cfg(test)]
    pub(crate) fn reserved_branch_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .reserved_branches
    }
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
