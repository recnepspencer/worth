//! Definition admission refuses before changing the index inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DerivedIndexRegistrationDenial {
    IdentityExhausted,
    PublicationInProgress,
    /// A path materialization whose steps do not chain from its principal
    /// kind, whose closures leave their kind, that has no step or more than
    /// `MATERIALIZED_PATH_MAXIMUM_STEPS`, or that admits no pair.
    InvalidPathMaterialization,
}
