mod close_order;
mod observation_inventory;
pub(crate) use close_order::PendingProductHeadClose;
mod installation;
#[cfg(test)]
pub(crate) mod installation_unwind;
mod installed_entries;
mod reservation;
mod served_roots;
pub(crate) use installation::ProductBranchInstallationWitness;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::identity::{ProductBranchIdentity, ProductBranchIncarnation, RuntimeWorldOwnerIdentity};

use super::{
    ProductBranchName, ProductBranchObservation, ProductBranchReferenceCell,
    ProductBranchReferenceRetirement, ProductBranchReferenceSnapshot,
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
    root: Arc<Mutex<Option<SelectedProductRoot>>>,
    /// Every branch an adoption has selected as root. A gesture
    /// fork outside this set was never settled.
    served_roots: served_roots::ServedRoots,
    pub(crate) root_movement: Arc<Mutex<()>>,
    pub(crate) root_recovery_required: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Debug)]
struct SelectedProductRoot {
    occurrence: ProductBranchIncarnation,
    adopted: bool,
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
            root: Arc::default(),
            served_roots: Arc::default(),
            root_movement: Arc::default(),
            root_recovery_required: Arc::default(),
        }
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
        self.root
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|root| root.occurrence)
    }

    pub(crate) fn root_cell(&self) -> Option<ProductBranchReferenceCell> {
        self.root_occurrence()
            .and_then(|occurrence| self.branch_cell_by_lifecycle(occurrence))
    }

    pub(crate) fn install_root(&self, occurrence: ProductBranchIncarnation, adopted: bool) {
        if adopted {
            self.mark_served_root(occurrence);
        }
        *self
            .root
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(SelectedProductRoot {
            occurrence,
            adopted,
        });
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
        self.root
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|root| root.adopted && root.occurrence == occurrence)
    }

    fn remove_root(&self, occurrence: ProductBranchIncarnation) {
        let mut root = self
            .root
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if root
            .as_ref()
            .is_some_and(|root| root.occurrence == occurrence)
        {
            *root = None;
        }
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

    /// Release one installed product reference. The retired incarnation is
    /// returned with the cell because it, not the name-keyed identity, is what
    /// the custody records of this occurrence are keyed by.
    pub(crate) fn retire(
        &self,
        observed: &ProductBranchObservation,
    ) -> Result<
        (
            ProductBranchReferenceCell,
            ProductBranchIncarnation,
            ProductBranchReferenceRetirement,
            Option<crate::identity::CompositeCommitIdentity>,
        ),
        ProductBranchRegistryDenial,
    > {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if observed.owner_identity() != state.owner {
            return Err(ProductBranchRegistryDenial::ForeignOwner);
        }
        let branch = observed.branch_identity();
        // The observation proves this occurrence was installed. Only the live
        // occurrence index is needed to tell whether that same one remains.
        if state
            .entries
            .get(branch)
            .is_none_or(|entry| entry.lifecycle != observed.lifecycle_incarnation())
        {
            return Err(ProductBranchRegistryDenial::AlreadyRetired);
        }
        let retirement = state
            .entries
            .get(branch)
            .expect("the observed incarnation was checked under the registry guard")
            .cell
            .retire()
            .map_err(|_| ProductBranchRegistryDenial::AlreadyInstalled)?;
        let entry = release_installed_entry(&mut state, branch)
            .expect("the observed incarnation was checked under the registry guard");
        self.remove_root(entry.lifecycle);
        Ok((
            entry.cell,
            entry.lifecycle,
            retirement,
            entry.retirement_boundary,
        ))
    }

    pub(crate) fn retire_permitted(
        &self,
        observed: &ProductBranchObservation,
        permit: super::WorldProductRetirementPermit,
    ) -> Result<
        (
            ProductBranchReferenceCell,
            ProductBranchIncarnation,
            ProductBranchReferenceRetirement,
            Option<crate::identity::CompositeCommitIdentity>,
        ),
        ProductBranchRegistryDenial,
    > {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if observed.owner_identity() != state.owner {
            permit.proven_no_effect();
            return Err(ProductBranchRegistryDenial::ForeignOwner);
        }
        let branch = observed.branch_identity();
        if state
            .entries
            .get(branch)
            .is_none_or(|entry| entry.lifecycle != observed.lifecycle_incarnation())
        {
            permit.proven_no_effect();
            return Err(ProductBranchRegistryDenial::AlreadyRetired);
        }
        let retirement = permit.finalize_retirement();
        let entry = release_installed_entry(&mut state, branch)
            .expect("the observed incarnation was checked under the registry guard");
        self.remove_root(entry.lifecycle);
        Ok((
            entry.cell,
            entry.lifecycle,
            retirement,
            entry.retirement_boundary,
        ))
    }

    pub(crate) fn retire_readmitted_by_lifecycle(
        &self,
        lifecycle: ProductBranchIncarnation,
    ) -> Result<
        (ProductBranchReferenceCell, ProductBranchReferenceRetirement),
        ProductBranchRegistryDenial,
    > {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let branch = state
            .lifecycles
            .get(&lifecycle)
            .cloned()
            .ok_or(ProductBranchRegistryDenial::AlreadyRetired)?;
        let retirement = state
            .entries
            .get(&branch)
            .expect("lifecycle index matches installed entry")
            .cell
            .retire()
            .map_err(|_| ProductBranchRegistryDenial::AlreadyInstalled)?;
        let entry = release_installed_entry(&mut state, &branch)
            .expect("lifecycle index matches installed entry");
        self.remove_root(entry.lifecycle);
        Ok((entry.cell, retirement))
    }
}

/// Take one installed occurrence out of every index that names it. Retirement
/// and close both release a product reference, and both release exactly this
/// much: one authority, so neither can leave an index the other clears.
fn release_installed_entry(
    state: &mut ProductBranchRegistryState,
    branch: &ProductBranchIdentity,
) -> Option<ProductBranchRegistryEntry> {
    let entry = state.entries.remove(branch)?;
    // A clone of the cell may outlive the registry entry; its head no longer
    // owns history either way.
    entry.cell.seat_head(false);
    state.lifecycles.remove(&entry.lifecycle);
    Some(entry)
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
