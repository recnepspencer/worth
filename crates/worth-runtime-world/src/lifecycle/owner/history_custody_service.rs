use super::RuntimeWorldOwnerRoot;
use crate::durability::{WorldDurableFrameDenial, WorldDurableMediumDenial};
use crate::history::{CompositeHistoryCatalogDenial, RuntimeWorldPerformedPublicationProtection};
use crate::identity::CompositeCommitIdentity;
use crate::lifecycle::RuntimeWorldHistoryCustodyService;

impl<D, I, E, Ctx, T> RuntimeWorldHistoryCustodyService for RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    fn blind_history_occurrence(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        identity: &CompositeCommitIdentity,
    ) -> Result<Option<[u8; 32]>, WorldDurableMediumDenial> {
        if identity.owner_identity() != self.owner_identity() {
            return Err(WorldDurableFrameDenial::IdentityMismatch.into());
        }
        let Some(owner) = self.owner_identity().durable() else {
            return Ok(None);
        };
        let commit = worth_foundational::facade::DurableCompositeCommitIdentity::from_recorded(
            owner,
            identity.ordinal(),
        );
        self.state
            .durable
            .as_ref()
            .ok_or(WorldDurableMediumDenial::Unavailable)?
            .blind_history_occurrence(request, commit)
            .map(Some)
    }

    fn protect_performed_publication(
        &self,
        identity: &CompositeCommitIdentity,
    ) -> Result<RuntimeWorldPerformedPublicationProtection, CompositeHistoryCatalogDenial> {
        self.state.history.protect_performed_publication(identity)
    }
}
