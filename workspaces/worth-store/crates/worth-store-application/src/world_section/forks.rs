//! The actual admitted Home lends Host its one fork catalog.
use super::WorldReadmittedApplicationHome;
use std::sync::Arc;
impl WorldReadmittedApplicationHome<(), (), (), (), ()> {
    /// The catalog governs branches, so it is read before any of them serves.
    pub fn forks(&self) -> Arc<crate::HomeForkCatalog> {
        self.home.forks()
    }
}
