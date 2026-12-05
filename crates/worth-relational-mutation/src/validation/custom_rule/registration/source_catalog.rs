//! Borrow the rule’s declared managed source programs and dispatch mode.
use super::{CustomInvariantRegistration, ManagedIndexSourceProgram};

#[doc(hidden)]
pub trait CustomInvariantSourceCatalogOwnerPort {
    fn managed_sources(&self) -> &[ManagedIndexSourceProgram];
    fn dispatches_by_source(&self) -> bool;
}

impl CustomInvariantSourceCatalogOwnerPort for CustomInvariantRegistration {
    fn managed_sources(&self) -> &[ManagedIndexSourceProgram] {
        &self.managed_sources
    }
    fn dispatches_by_source(&self) -> bool {
        self.dispatch_by_source
    }
}
