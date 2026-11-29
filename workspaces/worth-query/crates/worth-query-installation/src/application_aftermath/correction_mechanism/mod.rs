//! Installed correction-mechanism axis.
mod preimage_relation;
pub use preimage_relation::InstalledPreImageRelationLocus;

mod compensation;
mod recorded_inverse;

pub use compensation::InstalledCompensation;
pub use recorded_inverse::{
    InstalledPreImageDemand, InstalledPreImageLocus,
};

/// Installed correction mechanism for one aftermath contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InstalledCorrectionMechanism {
    Compensation(InstalledCompensation),
}

impl InstalledCorrectionMechanism {
    pub(crate) fn from_declared_compensation(
        declared: &worth_query_declaration::facade::application_aftermath::DeclaredCompensation,
    ) -> Self {
        Self::Compensation(InstalledCompensation::from_declared(declared))
    }
}
