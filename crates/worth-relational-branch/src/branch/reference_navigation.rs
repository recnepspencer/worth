//! Move one live branch head to the root of a commit its history retains.
//!
//! Navigation authors no commit. The branch keeps its identity; its reference
//! generation and truth version each advance by one, so no earlier basis of
//! the branch can compare current against the moved head.
use super::*;
use crate::branch::basis::AdmittedRelationalBranchBasis;
use crate::branch::lifecycle::denials::RelationalBranchNavigationDenial as Denial;
use crate::branch::reference_publication_cell::RelationalBranchPublicationStateGuard;
use crate::branch::root::RelationalBranchRoot;
use crate::history::retention::head_retirement::{
    RelationalHeadRetirementCapacity, RelationalHeadRetirementReservation,
};
use crate::history::retention::RelationalRetentionAcquisitionDenial;

/// Head custody reserved before the branch's publication state is entered.
/// Dropping it releases the reservation and moves nothing.
pub struct ReservedRelationalHeadNavigation {
    retirement: RelationalHeadRetirementCapacity,
    previous: Arc<RelationalBranchRoot>,
}

/// The exact next head state and its custody, prepared under the branch's
/// publication state. Only [`RelationalBranchPublicationStateGuard::install_navigation`]
/// consumes it.
pub struct PreparedRelationalHeadNavigation {
    retirement: RelationalHeadRetirementReservation,
    next: RelationalBranchReferenceMutableState,
    previous: Arc<RelationalBranchRoot>,
    root: Arc<RelationalBranchRoot>,
}

impl RelationalBranchReferenceCell {
    /// Reserve the retention that carries this head off its current root.
    pub fn reserve_head_navigation(
        &self,
        history: &crate::runtime::state::subsystems::history::HistorySubsystem,
    ) -> Result<ReservedRelationalHeadNavigation, Denial> {
        let previous = self.root().ok_or(Denial::OwnerUnavailable)?;
        let retirement = history
            .retention_binding()
            .reserve_head_retirement_capacity(&self.identity, &previous, &self.head_retention)
            .map_err(map_retention)?;
        Ok(ReservedRelationalHeadNavigation {
            retirement,
            previous,
        })
    }

    /// Issue the admitted basis the prepared head will carry once installed.
    /// It is registered with this branch, so it compares current exactly when
    /// the navigation has installed and nothing has moved since.
    pub fn issue_navigated_basis(
        &self,
        prepared: &PreparedRelationalHeadNavigation,
    ) -> Result<
        AdmittedRelationalBranchBasis,
        crate::branch::basis_denial::RelationalBranchBasisDenial,
    > {
        // The caller holds this branch's publication state, so the next head is
        // described from the prepared image, never by reading the live cell.
        let detached = Self {
            identity: self.identity.clone(),
            state: Arc::new(Mutex::new(prepared.next.clone())),
            basis_registry: Default::default(),
            coordination: Arc::clone(&self.coordination),
            head_retention: crate::history::retention::RelationalBranchHeadRetentionCell::fresh(),
            sharing_costs: Default::default(),
        };
        let descriptor =
            crate::branch::basis_admission::descriptor_for_cell(&detached, &prepared.root)?;
        let binding = self
            .head_retention
            .binding()
            .map_err(crate::branch::basis_retention::map_retention_acquisition_denial)?;
        let basis =
            crate::branch::basis_admission::issue_admitted_relational_branch_basis_with_retention(
                descriptor,
                self.identity.clone(),
                Arc::clone(&prepared.root),
                Some(self.publication_cell()),
                &binding,
            )?;
        self.basis_registry.register(basis)
    }
}

impl RelationalBranchPublicationStateGuard<'_> {
    /// Prepare moving this live head to `root`, which must be the retained
    /// root of `head`. Nothing is installed.
    pub fn prepare_navigation(
        &self,
        reserved: ReservedRelationalHeadNavigation,
        head: RelationalBranchTarget,
        root: Arc<RelationalBranchRoot>,
    ) -> Result<PreparedRelationalHeadNavigation, Denial> {
        let branch_id = self.identity().branch_id().clone();
        if self.lifecycle_posture()
            != crate::branch::lifecycle::RelationalBranchLifecyclePosture::Live
        {
            return Err(Denial::InactiveBranch(branch_id));
        }
        if !self
            .selected_root()
            .is_some_and(|current| Arc::ptr_eq(&current, &reserved.previous))
        {
            return Err(Denial::StaleExpectedHead);
        }
        if head.runtime_instance_id() != self.identity().runtime_instance_id() {
            return Err(Denial::TargetMismatch);
        }
        let target = FoundationalBranchTarget::basis(head);
        if self.observation().target() == &target {
            return Err(Denial::AlreadyAtTarget);
        }
        let generation = self
            .observation()
            .generation()
            .checked_advance()
            .map_err(|_| Denial::GenerationOverflow)?;
        let observation = RelationalBranchReferenceObservation::new(
            self.observation().branch_id().clone(),
            target,
            generation,
        );
        crate::branch::basis_axis_validation::require_root_matches_reference(&observation, &root)
            .map_err(|_| Denial::TargetMismatch)?;
        let truth_version = self
            .truth_version()
            .checked_advance()
            .ok_or(Denial::TruthVersionOverflow)?;
        let retirement = reserved
            .retirement
            .bind_current_head()
            .map_err(map_retention)?;
        let mut next = self.mutable_state().clone();
        next.observation = observation;
        next.truth_version = truth_version;
        next.root = Some(Arc::clone(&root));
        Ok(PreparedRelationalHeadNavigation {
            retirement,
            next,
            previous: reserved.previous,
            root,
        })
    }

    /// Install a prepared navigation. Cannot fail. Returns the displaced root
    /// so the caller drops it outside the branch's critical section.
    pub fn install_navigation(
        &mut self,
        prepared: PreparedRelationalHeadNavigation,
        history: &crate::runtime::state::subsystems::history::HistorySubsystem,
    ) -> NavigatedRelationalHead {
        let PreparedRelationalHeadNavigation {
            retirement,
            next,
            previous,
            root,
        } = prepared;
        let displaced = self.replace_with(next);
        retirement.transfer_head(&root).replace_head();
        history.move_branch_head_basis(Some(&previous), Some(&root));
        NavigatedRelationalHead {
            displaced,
            previous,
            root,
        }
    }
}

/// The roots a navigation moved between, kept until visibility follows.
pub struct NavigatedRelationalHead {
    displaced: Arc<RelationalBranchRoot>,
    previous: Arc<RelationalBranchRoot>,
    root: Arc<RelationalBranchRoot>,
}

impl NavigatedRelationalHead {
    /// Move head residency to the installed root, outside the branch's lock.
    pub fn settle_visibility(
        self,
        branch_id: &BranchId,
        visibility: crate::branch::head_visibility_inputs::BranchHeadVisibilityInputs<'_>,
    ) {
        let version = |root: &RelationalBranchRoot| {
            root.axes()
                .map(|axes| crate::identity::data::VersionId(axes.storage_version))
        };
        visibility.move_residency(
            branch_id,
            version(&self.previous),
            version(&self.root),
            None,
        );
        drop(self.displaced);
    }
}

fn map_retention(denial: RelationalRetentionAcquisitionDenial) -> Denial {
    match denial {
        RelationalRetentionAcquisitionDenial::CapacityExhausted
        | RelationalRetentionAcquisitionDenial::IdentityExhausted
        | RelationalRetentionAcquisitionDenial::RootSetTooLarge => {
            Denial::RetentionCapacityExhausted
        }
        RelationalRetentionAcquisitionDenial::OwnerUnavailable
        | RelationalRetentionAcquisitionDenial::BindingMismatch => {
            Denial::RetentionOwnerUnavailable
        }
    }
}
