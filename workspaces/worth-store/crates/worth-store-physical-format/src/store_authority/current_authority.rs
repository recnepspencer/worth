use crate::{StoreAspectBoundaryFact, StoreAspectIdentity, StorePhysicalBoundaryWitness};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreCurrentAuthorityWitness {
    boundary_fact: StoreAspectBoundaryFact,
}

impl StoreCurrentAuthorityWitness {
    pub(crate) const fn from_boundary_fact(boundary_fact: StoreAspectBoundaryFact) -> Self {
        Self { boundary_fact }
    }

    pub const fn identity(&self) -> &StoreAspectIdentity {
        self.boundary_fact.identity()
    }

    pub const fn boundary_fact(&self) -> &StoreAspectBoundaryFact {
        &self.boundary_fact
    }

    pub const fn physical_witness(&self) -> StorePhysicalBoundaryWitness {
        self.boundary_fact.authority_input().physical_witness()
    }

    pub fn authority_identity(&self) -> super::StoreCurrentAuthorityIdentity {
        super::StoreCurrentAuthorityIdentity::from_aspect_identity(self.identity())
    }
}

pub fn require_current_store_authority(
    boundary_fact: StoreAspectBoundaryFact,
) -> StoreCurrentAuthorityWitness {
    StoreCurrentAuthorityWitness::from_boundary_fact(boundary_fact)
}
