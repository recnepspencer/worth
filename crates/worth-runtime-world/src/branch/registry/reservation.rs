use crate::identity::{ProductBranchIdentity, ProductBranchIncarnation};
use std::sync::Arc;
mod durable_creation;
mod readmitted_branch;

use super::{
    ProductBranchInstallationWitness, ProductBranchName, ProductBranchObservation,
    ProductBranchReferenceCell, ProductBranchReferenceSnapshot, ProductBranchRegistry,
    ProductBranchRegistryDenial, ProductBranchRegistryEntry, ProductBranchRegistryState,
};

#[must_use = "a branch reservation must be installed or dropped"]
pub(crate) struct ProductBranchRegistryReservation {
    pub(super) registry: ProductBranchRegistry,
    owner: crate::identity::RuntimeWorldOwnerIdentity,
    name: Option<ProductBranchName>,
    root: bool,
    armed: bool,
    installation: Option<Arc<ProductBranchInstallationWitness>>,
}

impl std::fmt::Debug for ProductBranchRegistryReservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProductBranchRegistryReservation")
            .field("owner", &self.owner)
            .field("name", &self.name)
            .field("root", &self.root)
            .field("armed", &self.armed)
            .finish_non_exhaustive()
    }
}

impl Drop for ProductBranchRegistryReservation {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut state = self
            .registry
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(name) = &self.name {
            state.reserved_names.remove(name.as_str());
        }
        state.reserved_branches = state
            .reserved_branches
            .checked_sub(1)
            .expect("a live branch reservation owns one slot");
        self.armed = false;
    }
}

#[derive(Debug)]
pub(crate) enum ProductBranchSourceInstallDenial {
    Cancelled,
    Registry(ProductBranchRegistryDenial),
    SourceRetired,
    SourceDisplaced(ProductBranchReferenceSnapshot),
}

/// The failed reservation returns; the borrowed cell remains in caller custody.
#[derive(Debug)]
pub(crate) struct ProductBranchSourceInstallFailure {
    pub(crate) reservation: ProductBranchRegistryReservation,
    pub(crate) denial: ProductBranchSourceInstallDenial,
}

struct BranchInstallation<'a> {
    name: ProductBranchName,
    branch: ProductBranchIdentity,
    lifecycle: ProductBranchIncarnation,
    cell: &'a mut Option<ProductBranchReferenceCell>,
    snapshot: ProductBranchReferenceSnapshot,
    retirement_boundary: Option<crate::identity::CompositeCommitIdentity>,
}

impl ProductBranchRegistryReservation {
    pub(super) fn root(
        registry: ProductBranchRegistry,
        owner: crate::identity::RuntimeWorldOwnerIdentity,
    ) -> Self {
        Self {
            registry,
            owner,
            name: None,
            root: true,
            armed: true,
            installation: None,
        }
    }

    pub(super) fn named(
        registry: ProductBranchRegistry,
        owner: crate::identity::RuntimeWorldOwnerIdentity,
        name: ProductBranchName,
    ) -> Self {
        Self {
            registry,
            owner,
            name: Some(name),
            root: false,
            armed: true,
            installation: None,
        }
    }

    pub(crate) fn bind_creation_destination(
        &mut self,
        branch: ProductBranchIdentity,
        incarnation: ProductBranchIncarnation,
        generation: crate::identity::ProductBranchReferenceGeneration,
    ) -> Result<Arc<ProductBranchInstallationWitness>, ProductBranchRegistryDenial> {
        if self.root
            || !self.armed
            || self.installation.is_some()
            || branch.owner_identity() != self.owner
            || incarnation.owner_identity() != self.owner
            || self.name.as_ref() != Some(branch.name())
        {
            return Err(ProductBranchRegistryDenial::IdentityMismatch);
        }
        let witness = ProductBranchInstallationWitness::reserve(branch, incarnation, generation);
        self.installation = Some(Arc::clone(&witness));
        Ok(witness)
    }

    pub(crate) fn install_root_borrowed(
        &mut self,
        name: ProductBranchName,
        branch: ProductBranchIdentity,
        lifecycle: ProductBranchIncarnation,
        cell: &mut Option<ProductBranchReferenceCell>,
    ) -> Result<(), ProductBranchRegistryDenial> {
        self.install_borrowed(name, branch, lifecycle, cell, true, None)
    }

    pub(crate) fn install_horizon_branch_borrowed(
        &mut self,
        name: ProductBranchName,
        branch: ProductBranchIdentity,
        lifecycle: ProductBranchIncarnation,
        cell: &mut Option<ProductBranchReferenceCell>,
        retirement_boundary: Option<crate::identity::CompositeCommitIdentity>,
    ) -> Result<(), ProductBranchRegistryDenial> {
        self.install_borrowed(name, branch, lifecycle, cell, false, retirement_boundary)
    }

    fn install_borrowed(
        &mut self,
        name: ProductBranchName,
        branch: ProductBranchIdentity,
        lifecycle: ProductBranchIncarnation,
        cell: &mut Option<ProductBranchReferenceCell>,
        root: bool,
        retirement_boundary: Option<crate::identity::CompositeCommitIdentity>,
    ) -> Result<(), ProductBranchRegistryDenial> {
        let snapshot = cell.as_ref().expect("original branch destination").atomic_snapshot();
        let mut installed = BranchInstallation {
            name, branch, lifecycle, cell, snapshot, retirement_boundary,
        };
        self.admits_installation(&installed, root)?;
        let registry = self.registry.clone();
        self.insert_installed(&mut registry.state.lock().unwrap_or_else(|e| e.into_inner()), &mut installed)
    }

    /// Keep the destination in the owner's lease through validation and the
    /// source guard. Only actual insertion takes it. Registry then source-cell
    /// is the existing lock order; neither lock spans a component-owner call.
    pub(crate) fn install_from_source(
        self,
        source: &ProductBranchObservation,
        branch: ProductBranchIdentity,
        lifecycle: ProductBranchIncarnation,
        cell: &mut Option<ProductBranchReferenceCell>,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<(), ProductBranchSourceInstallFailure> {
        self.install_from_source_kind(
            source,
            branch,
            lifecycle,
            cell,
            cancellation,
            crate::branch::BranchCreationSourceKind::Current,
        )
    }

    pub(crate) fn install_from_retained_source(
        self,
        source: &ProductBranchObservation,
        branch: ProductBranchIdentity,
        lifecycle: ProductBranchIncarnation,
        cell: &mut Option<ProductBranchReferenceCell>,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
    ) -> Result<(), ProductBranchSourceInstallFailure> {
        self.install_from_source_kind(
            source,
            branch,
            lifecycle,
            cell,
            cancellation,
            crate::branch::BranchCreationSourceKind::Retained,
        )
    }

    fn install_from_source_kind(
        mut self,
        source: &ProductBranchObservation,
        branch: ProductBranchIdentity,
        lifecycle: ProductBranchIncarnation,
        cell: &mut Option<ProductBranchReferenceCell>,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
        source_kind: crate::branch::BranchCreationSourceKind,
    ) -> Result<(), ProductBranchSourceInstallFailure> {
        self.install_from_source_borrowed(source, branch, lifecycle, cell, cancellation, source_kind)
            .map_err(|denial| ProductBranchSourceInstallFailure { reservation: self, denial })
    }

    fn install_from_source_borrowed(
        &mut self,
        source: &ProductBranchObservation,
        branch: ProductBranchIdentity,
        lifecycle: ProductBranchIncarnation,
        cell: &mut Option<ProductBranchReferenceCell>,
        cancellation: &crate::publication::RuntimeWorldCancellationToken,
        source_kind: crate::branch::BranchCreationSourceKind,
    ) -> Result<(), ProductBranchSourceInstallDenial> {
        let name = self
            .name
            .clone()
            .ok_or(ProductBranchSourceInstallDenial::Registry(
                ProductBranchRegistryDenial::ReservationMissing,
            ))?;
        let snapshot = cell
            .as_ref()
            .expect("the caller retains its destination cell")
            .atomic_snapshot();
        let mut installed = BranchInstallation {
            name,
            branch,
            lifecycle,
            cell,
            snapshot,
            retirement_boundary: Some(source.selected_commit().clone()),
        };
        self.admits_installation(&installed, false)
            .map_err(ProductBranchSourceInstallDenial::Registry)?;
        let registry = self.registry.clone();
        let mut state = registry.state.lock().unwrap_or_else(|e| e.into_inner());
        let source_cell = state
            .entries
            .get(source.branch_identity())
            .map(|entry| entry.cell.clone())
            .ok_or(ProductBranchSourceInstallDenial::SourceRetired)?;
        if source_kind == crate::branch::BranchCreationSourceKind::Retained {
            // Registry custody excludes retirement across insertion. The two
            // independently forked destination components no longer depend on
            // the source's mutable head, but its exact occurrence must live.
            if source_cell.atomic_snapshot().lifecycle_incarnation()
                != source.lifecycle_incarnation()
                || source_cell.is_retired_or_retiring()
            {
                return Err(ProductBranchSourceInstallDenial::SourceRetired);
            }
            if cancellation.is_cancelled() {
                return Err(ProductBranchSourceInstallDenial::Cancelled);
            }
            return self
                .insert_installed(&mut state, &mut installed)
                .map_err(ProductBranchSourceInstallDenial::Registry);
        }
        match source_cell.while_current(source, &mut installed, |installed| {
            if cancellation.is_cancelled() {
                return Err(ProductBranchSourceInstallDenial::Cancelled);
            }
            self.insert_installed(&mut state, installed)
                .map_err(ProductBranchSourceInstallDenial::Registry)
        }) {
            Ok(result) => result,
            Err((observed, _)) => Err(ProductBranchSourceInstallDenial::SourceDisplaced(observed)),
        }
    }

    fn admits_installation(
        &self,
        installed: &BranchInstallation<'_>,
        root: bool,
    ) -> Result<(), ProductBranchRegistryDenial> {
        if self.root != root || !self.armed {
            return Err(ProductBranchRegistryDenial::ReservationMissing);
        }
        if installed.branch.owner_identity() != self.owner
            || installed.lifecycle.owner_identity() != self.owner
            || (!root && self.name.as_ref() != Some(&installed.name))
            || installed.branch.name() != &installed.name
            || installed.snapshot.owner_identity() != self.owner
            || installed.snapshot.branch_identity() != &installed.branch
            || installed.snapshot.lifecycle_incarnation() != installed.lifecycle
            || self
                .installation
                .as_ref()
                .is_some_and(|w| !w.admits(&installed.snapshot))
        {
            return Err(ProductBranchRegistryDenial::IdentityMismatch);
        }
        Ok(())
    }

    fn insert_installed(
        &mut self,
        state: &mut ProductBranchRegistryState,
        installed: &mut BranchInstallation<'_>,
    ) -> Result<(), ProductBranchRegistryDenial> {
        if self.root && self.registry.root_occurrence().is_some() {
            return Err(ProductBranchRegistryDenial::AlreadyInstalled);
        }
        if state.reserved_branches == 0 {
            return Err(ProductBranchRegistryDenial::ReservationMissing);
        }
        if state.entries.contains_key(&installed.branch) {
            return Err(ProductBranchRegistryDenial::BranchAlreadyInstalled);
        }
        if state.lifecycles.contains_key(&installed.lifecycle) {
            return Err(ProductBranchRegistryDenial::LifecycleAlreadyInstalled);
        }
        if self.root && state.reserved_names.contains(installed.name.as_str()) {
            return Err(ProductBranchRegistryDenial::NameAlreadyReserved);
        }
        if !self.root && !state.reserved_names.contains(installed.name.as_str()) {
            return Err(ProductBranchRegistryDenial::ReservationMissing);
        }
        // Exact lookup storage and branch capacity were admitted before effects.
        // The ordered visit index grows on insertion under this same custody lock.
        installed
            .cell
            .as_ref()
            .expect("validated destination remains borrowed")
            .seat_head(true);
        let cell = installed
            .cell
            .take()
            .expect("validated destination remains borrowed");
        state.entries.insert(
            installed.branch.clone(),
            ProductBranchRegistryEntry {
                lifecycle: installed.lifecycle,
                cell,
                retirement_boundary: installed.retirement_boundary.clone(),
            },
        );
        state
            .lifecycles
            .insert(installed.lifecycle, installed.branch.clone());
        state.reserved_branches -= 1;
        self.armed = false;
        if let Some(witness) = &self.installation {
            witness.record_installation(installed.snapshot.selected_commit().clone());
        }
        state.reserved_names.remove(installed.name.as_str());
        if self.root {
            self.registry.install_root(installed.lifecycle, false);
        }
        #[cfg(test)]
        if self.installation.is_some() {
            super::installation_unwind::after_installed();
        }
        Ok(())
    }
}

pub(super) fn reserve_slot(
    state: &mut ProductBranchRegistryState,
) -> Result<(), ProductBranchRegistryDenial> {
    let occupied = state
        .entries
        .len()
        .checked_add(state.reserved_branches)
        .ok_or(ProductBranchRegistryDenial::CapacityExhausted)?;
    if state
        .maximum_branches
        .is_some_and(|maximum| occupied >= maximum)
    {
        return Err(ProductBranchRegistryDenial::CapacityExhausted);
    }
    let reserved = state
        .reserved_branches
        .checked_add(1)
        .ok_or(ProductBranchRegistryDenial::CapacityExhausted)?;
    state
        .entries
        .try_reserve(reserved)
        .map_err(|_| ProductBranchRegistryDenial::CapacityExhausted)?;
    state
        .lifecycles
        .try_reserve(reserved)
        .map_err(|_| ProductBranchRegistryDenial::CapacityExhausted)?;
    state.reserved_branches = reserved;
    Ok(())
}
