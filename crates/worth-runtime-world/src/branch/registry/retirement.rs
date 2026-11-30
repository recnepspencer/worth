//! Releasing installed product references.
use super::{
    ProductBranchRegistry, ProductBranchRegistryDenial, ProductBranchRegistryEntry,
    ProductBranchRegistryState,
};
use crate::branch::{
    ProductBranchObservation, ProductBranchReferenceCell, ProductBranchReferenceCellDenial,
    ProductBranchReferenceRetirement, WorldProductRetirementPermit,
};
use crate::identity::{ProductBranchIdentity, ProductBranchIncarnation};

impl ProductBranchRegistry {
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
            .retire(observed.move_decision())
            .map_err(|denial| match denial {
                ProductBranchReferenceCellDenial::Protection(denial) => {
                    ProductBranchRegistryDenial::Protection(denial)
                }
                _ => ProductBranchRegistryDenial::AlreadyInstalled,
            })?;
        let entry = self
            .release_installed_entry(&mut state, branch)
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
        permit: WorldProductRetirementPermit,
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
        let entry = self
            .release_installed_entry(&mut state, branch)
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
            .restore_retired()
            .map_err(|_| ProductBranchRegistryDenial::AlreadyInstalled)?;
        let entry = self
            .release_installed_entry(&mut state, &branch)
            .expect("lifecycle index matches installed entry");
        self.remove_root(entry.lifecycle);
        Ok((entry.cell, retirement))
    }

    /// Take one installed occurrence out of every index that names it. Retirement
    /// and close both release a product reference, and both release exactly this
    /// much: one authority, so neither can leave an index the other clears.
    fn release_installed_entry(
        &self,
        state: &mut ProductBranchRegistryState,
        branch: &ProductBranchIdentity,
    ) -> Option<ProductBranchRegistryEntry> {
        let entry = state.entries.remove(branch)?;
        // A clone of the cell may outlive the registry entry; its head no longer
        // owns history either way.
        entry.cell.seat_head(false);
        state.lifecycles.remove(&entry.lifecycle);
        self.revisions.remove(entry.lifecycle);
        Some(entry)
    }
}
