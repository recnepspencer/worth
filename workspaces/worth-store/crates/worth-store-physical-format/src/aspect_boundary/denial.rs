use crate::PhysicalAuthorityScope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreAspectNativeDenial {
    IdentityMismatch,
    LocatorIdentityMismatch,
    PhysicalAuthorityScopeMismatch(PhysicalAuthorityScope),
    ProjectionMaskNotAdmitted,
    MutationMaskNotAdmitted,
    DiagnosticMaskNotAdmitted,
}
