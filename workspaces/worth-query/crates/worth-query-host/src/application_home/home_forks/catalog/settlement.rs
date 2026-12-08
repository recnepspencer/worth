//! Resume the catalog's outstanding record and enumerate incomplete forks.
use super::{CatalogState, Denial, HomeForkCatalog, HomeForkId};
use worth_execution::ExecutionRequest;

impl HomeForkCatalog {
    pub(crate) fn checkpoint(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<worth_store_application::EncodedHomeFrame, Denial> {
        self.readmit(request)?;
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        state.ledger.checkpoint(request)
    }

    /// Only declarations and retirements that still need settlement. The
    /// ordinary fully settled path is independent of catalog history size.
    pub fn unsettled_forks(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Vec<HomeForkId>, Denial> {
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        Ok(state.ledger.unsettled())
    }

    pub(super) fn settle_unresolved(
        &self,
        request: &ExecutionRequest<'_, '_>,
        state: &mut CatalogState,
    ) -> Result<(), Denial> {
        if let Some(earlier) = state.unresolved.take() {
            match self.write(request, state, earlier) {
                Ok(_) | Err(Denial::RecordNotWritten) => {}
                Err(cause) => return Err(cause),
            }
        }
        Ok(())
    }
}
