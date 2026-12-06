//! Immutable global visibility and its Native S8 observation source.
use super::{
    ExpectedSubstrateRev, GlobalRelationalDenial, GlobalRelationalWorld, SubstrateReadLoan,
};
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    authorization::{
        RelationalAuthorizationObservationDenial, RelationalAuthorizationObservationEvidence,
        RelationalAuthorizationObservationPlan, RelationalAuthorizationPathPlan,
    },
    branch::AdmittedRelationalBranchBasis,
    identity::{EntityId, KindId},
    indexes::{
        BoundedEntityFieldLookupDenial, BoundedEntityFieldLookupOutcome,
        BoundedEntityFieldSelectedLookup, BoundedIndexParityMode, DerivedIndexId,
        DerivedIndexMaintenanceBudget, DerivedIndexMaintenanceDenial,
    },
    runtime::VisibilityProjectionView,
    snapshots::{RelationalSnapshotAdmissionDenial, RelationalSnapshotReleaseDenial},
};

pub struct GlobalRelationalRead<'world> {
    world: &'world GlobalRelationalWorld,
    pub(super) basis: AdmittedRelationalBranchBasis,
    loan: SubstrateReadLoan<VisibilityProjectionView>,
}

pub struct GlobalAuthorizationSubject {
    pub principal: (EntityId, KindId),
    pub scope: (EntityId, KindId),
    pub paths: Vec<RelationalAuthorizationPathPlan>,
}

#[derive(Debug)]
pub enum GlobalAuthorizationObservationDenial {
    Snapshot(RelationalSnapshotAdmissionDenial),
    Plan,
    Observation(RelationalAuthorizationObservationDenial),
    Release(RelationalSnapshotReleaseDenial),
}

impl GlobalRelationalWorld {
    pub(super) fn open_read(&self) -> Result<GlobalRelationalRead<'_>, GlobalRelationalDenial> {
        let basis = self
            .current_basis()
            .map_err(GlobalRelationalDenial::Basis)?;
        let visibility = self
            .runtime
            .read_truth()
            .project_observation(&basis.observation())
            .map_err(GlobalRelationalDenial::Basis)?;
        let loan = SubstrateReadLoan::new(self.current_revision(), visibility);
        Ok(GlobalRelationalRead {
            world: self,
            basis,
            loan,
        })
    }
}

impl GlobalRelationalRead<'_> {
    pub const fn rev(&self) -> ExpectedSubstrateRev {
        self.loan.rev()
    }

    pub const fn visibility(&self) -> &VisibilityProjectionView {
        self.loan.visibility()
    }

    pub fn lookup_field(
        &self,
        lookup: BoundedEntityFieldSelectedLookup<'_>,
        parity: BoundedIndexParityMode,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<BoundedEntityFieldLookupOutcome, BoundedEntityFieldLookupDenial> {
        self.world
            .runtime
            .index_access()
            .execute_bounded_entity_field_lookup(lookup, parity, request)
    }

    /// Makes the bound field index available for this exact observation.
    pub fn ensure_field_index(
        &self,
        index: DerivedIndexId,
        budget: DerivedIndexMaintenanceBudget,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), DerivedIndexMaintenanceDenial> {
        self.world
            .runtime
            .index_authority()
            .ensure_selected_entity_field_indexes_for_basis(&[index], &self.basis, budget, request)
            .map(|_| ())
    }

    /// Observes grants against this exact global visibility basis.
    pub fn observe_authorization(
        &self,
        request: &ExecutionRequest<'_, '_>,
        subject: GlobalAuthorizationSubject,
    ) -> Result<RelationalAuthorizationObservationEvidence, GlobalAuthorizationObservationDenial>
    {
        use GlobalAuthorizationObservationDenial as Denial;
        let native = &self.world.runtime;
        let snapshots = native.snapshots();
        let snapshot = snapshots
            .snapshot_for_observation(&self.basis.observation())
            .map_err(Denial::Snapshot)?;
        let evidence = RelationalAuthorizationObservationPlan::try_new(
            snapshot.clone(),
            subject.principal.0,
            subject.scope.0,
            subject.principal.1,
            subject.scope.1,
            subject.paths,
        )
        .map_err(|_| Denial::Plan)
        .and_then(|plan| {
            native
                .observe_authorization(plan, request)
                .map_err(Denial::Observation)
        });
        let release = snapshots
            .release_snapshot(&snapshot)
            .map_err(Denial::Release);
        evidence.and_then(|evidence| release.map(|_| evidence))
    }
}
