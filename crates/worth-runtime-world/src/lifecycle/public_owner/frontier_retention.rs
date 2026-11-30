use super::RuntimeWorldOwner;
use crate::retention::frontier_index::{FrontierAtTimeDenial, PublishedFrontier};
use crate::retention::frontier_pin::{
    RetentionPortDenial, RuntimeWorldFrontierRetention, RuntimeWorldRetentionPort,
};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_foundational::time::AttestedTime;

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

    /// The whole-Home frontier published last at or before `at`.
    ///
    /// Every frontier this Home ever published is considered. The one found must
    /// still be retained: the Home's newest, or one a live pin holds. Otherwise
    /// the answer is refused; an older retained frontier never replaces it.
    /// The answer pins nothing.
    pub fn frontier_at_time(
        &self,
        request: &ExecutionRequest<'_, '_>,
        at: AttestedTime,
    ) -> Result<PublishedFrontier, FrontierAtTimeDenial> {
        let pinned = match self.retention_port() {
            Some(retention) => retention
                .pinned_world_positions(request)
                .map_err(FrontierAtTimeDenial::Retention)?,
            None => Default::default(),
        };
        self.root
            .state
            .frontiers
            .resolve_at_time(at, |sequence| pinned.contains(&sequence))
            .map_err(FrontierAtTimeDenial::AsOf)
    }
}
