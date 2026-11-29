//! Versioned comparison data; operational custody is always freshly admitted.
use serde::{Deserialize, Serialize};
use worth_relational::facade::branch::RelationalBranchBasisDescriptor;
use worth_runtime_world::facade::{ProductBranchObservation, ProductBranchReferenceDescription};

const EXPECTED_PRODUCT_BASIS_DESCRIPTION_VERSION: u16 = 1;

/// Store this value as ordinary domain data, then ask the installed runtime to
/// select it again. Its fields retain neither readers nor execution authority.
/// Directory coordinates can be readmitted by the same Home after reopening.
/// Memory coordinates remain scoped to the original live installation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorthQueryExpectedProductBasisDescription {
    format_version: u16,
    #[serde(with = "world_encoding::ReferenceDescription")]
    world: ProductBranchReferenceDescription,
    native: RelationalBranchBasisDescriptor,
}

impl WorthQueryExpectedProductBasisDescription {
    pub fn from_observation(observation: &ProductBranchObservation) -> Self {
        Self {
            format_version: EXPECTED_PRODUCT_BASIS_DESCRIPTION_VERSION,
            world: ProductBranchReferenceDescription::from_observation(observation),
            native: observation.basis().relational_basis().descriptor().clone(),
        }
    }

    pub fn version(&self) -> (u16, u16) {
        (
            EXPECTED_PRODUCT_BASIS_DESCRIPTION_VERSION,
            self.format_version,
        )
    }

    pub fn world(&self) -> &ProductBranchReferenceDescription {
        &self.world
    }

    pub fn native(&self) -> &RelationalBranchBasisDescriptor {
        &self.native
    }
}

mod world_encoding;
