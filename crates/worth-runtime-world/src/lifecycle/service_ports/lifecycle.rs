use super::super::ports::RuntimeWorldLifecycleService;
use super::super::RuntimeWorldOwnerUnavailable;
use std::sync::{Arc, Weak};

/// Weak access to the owning World's lifecycle service.
#[derive(Clone)]
pub struct RuntimeWorldLifecyclePort {
    owner: Weak<dyn RuntimeWorldLifecycleService + Send + Sync>,
}
impl RuntimeWorldLifecyclePort {
    pub(in crate::lifecycle) fn new(
        owner: Weak<dyn RuntimeWorldLifecycleService + Send + Sync>,
    ) -> Self {
        Self { owner }
    }
    fn service(
        &self,
    ) -> Result<Arc<dyn RuntimeWorldLifecycleService + Send + Sync>, RuntimeWorldOwnerUnavailable>
    {
        let service = self
            .owner
            .upgrade()
            .ok_or_else(RuntimeWorldOwnerUnavailable::new)?;
        if !service.is_available() {
            return Err(RuntimeWorldOwnerUnavailable::new());
        }
        Ok(service)
    }
    pub fn bootstrap_root(
        &self,
        intent: crate::branch::RuntimeWorldBootstrapIntent,
    ) -> Result<crate::branch::RuntimeWorldBootstrapOutcome, RuntimeWorldOwnerUnavailable> {
        Ok(self.service()?.bootstrap_root(intent))
    }
    /// The authentic owner borrow keeps this exact root alive through every
    /// return, including Busy/Stopped after partial retirement. No weak upgrade
    /// can become a last-root destructor on the request-bound close path.
    ///
    /// ```compile_fail,E0382
    /// use worth_runtime_world::facade::RuntimeWorldOwner;
    /// fn close_after_drop(owner: RuntimeWorldOwner<(), (), (), (), ()>,
    ///     request: &worth_execution::ExecutionRequest<'_, '_>) {
    ///     let port = owner.lifecycle_port();
    ///     drop(owner);
    ///     port.close(request, &owner).unwrap();
    /// }
    /// ```
    pub fn close<D, I, E, Ctx, T>(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        owner: &super::super::RuntimeWorldOwner<D, I, E, Ctx, T>,
    ) -> Result<
        super::super::RuntimeWorldCloseReport,
        super::super::RuntimeWorldServiceDenial<super::super::RuntimeWorldCloseDenial>,
    >
    where
        D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
        I: Copy + Ord + Send + Sync + 'static,
        E: Send + Sync + 'static,
        Ctx: Send + Sync + 'static,
        T: Copy + Ord + Send + Sync + 'static,
    {
        // Close alone may reach the SAME owner in Closing to resume its task.
        // All ordinary operations continue using service() and require Open.
        let expected = Arc::downgrade(&owner.root.to_arc());
        let expected: Weak<dyn RuntimeWorldLifecycleService + Send + Sync> = expected;
        if !Weak::ptr_eq(&self.owner, &expected) {
            return Err(RuntimeWorldOwnerUnavailable::new().into());
        }
        RuntimeWorldLifecycleService::close(owner.root.as_ref(), request)
            .map_err(super::super::RuntimeWorldServiceDenial::Denied)
    }
}
