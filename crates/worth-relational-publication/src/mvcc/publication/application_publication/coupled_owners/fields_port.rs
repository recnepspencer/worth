//! Read-only owner custody fields for the Native coupled-assembly crate.
use super::*;

#[doc(hidden)]
pub trait RelationalAuthoredCoupledOwnersFieldsPort: Sized {
    fn corrective_root(&self) -> &Option<AuthoredRootCorrespondence>;
    fn stages(&self) -> &Vec<EntityId>;

    fn before(&self) -> &AdmittedRelationalBranchBasis;
    fn retirements(&self) -> &Vec<RelationalRequiredOutputPublication>;
    fn source(&self) -> &CoupledSource;
}

impl RelationalAuthoredCoupledOwnersFieldsPort for RelationalAuthoredCoupledOwners {
    fn corrective_root(&self) -> &Option<AuthoredRootCorrespondence> {
        &self.corrective_root
    }

    fn stages(&self) -> &Vec<EntityId> {
        &self.stages
    }

    fn before(&self) -> &AdmittedRelationalBranchBasis {
        &self.before
    }
    fn retirements(&self) -> &Vec<RelationalRequiredOutputPublication> {
        &self.retirements
    }
    fn source(&self) -> &CoupledSource {
        &self.source
    }
}
