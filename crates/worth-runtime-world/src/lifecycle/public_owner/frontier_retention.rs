use super::RuntimeWorldOwner;
use crate::retention::frontier_pin::{
    RetentionPortDenial, RuntimeWorldFrontierRetention, RuntimeWorldRetentionPort,
};
use std::sync::Arc;

impl<D, I, E, Ctx, T> RuntimeWorldOwner<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Install the composing Home's physical retention owner. Its root pins
    /// and reclamation fence remain with that owner for the life of the Home.
    pub fn install_frontier_retention(
        &mut self,
        retention: Arc<dyn RuntimeWorldRetentionPort>,
    ) -> Result<(), RetentionPortDenial> {
        self.root
            .state
            .frontier_retention
            .set(retention)
            .map_err(|_| RetentionPortDenial::AlreadyInstalled)
    }

    /// Borrow this Home's installed whole-frontier retention capability.
    /// Physical settlement can continue during close while the Home is owned.
    pub fn retention_port(&self) -> Option<RuntimeWorldFrontierRetention<'_>> {
        self.root
            .state
            .frontier_retention
            .get()
            .map(|retention| RuntimeWorldFrontierRetention::new(retention.as_ref()))
    }
}
