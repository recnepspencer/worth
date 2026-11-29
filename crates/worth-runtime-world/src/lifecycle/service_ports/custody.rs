use std::sync::{Arc, Weak};

use crate::durability::WorldDurableMediumDenial;
use crate::history::{CompositeHistoryCatalogDenial, RuntimeWorldPerformedPublicationProtection};
use crate::identity::CompositeCommitIdentity;
use crate::lifecycle::availability::RuntimeWorldAvailability;
use crate::lifecycle::{RuntimeWorldOwnerUnavailable, RuntimeWorldServiceDenial};

pub(crate) trait RuntimeWorldHistoryCustodyService:
    RuntimeWorldAvailability + Send + Sync
{
    fn blind_history_occurrence(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        identity: &CompositeCommitIdentity,
    ) -> Result<Option<[u8; 32]>, WorldDurableMediumDenial>;

    fn protect_performed_publication(
        &self,
        identity: &CompositeCommitIdentity,
    ) -> Result<RuntimeWorldPerformedPublicationProtection, CompositeHistoryCatalogDenial>;
}

/// Weak authority to acquire independent retention for a performed publication.
#[derive(Clone)]
pub struct RuntimeWorldHistoryCustodyPort {
    owner: Weak<dyn RuntimeWorldHistoryCustodyService>,
}

impl RuntimeWorldHistoryCustodyPort {
    pub(crate) fn from_service(owner: Arc<dyn RuntimeWorldHistoryCustodyService>) -> Self {
        Self {
            owner: Arc::downgrade(&owner),
        }
    }

    /// Produce a reopen-stable disclosure value for a commit in this Home's
    /// durable namespace. A Memory owner has no durable blinding key.
    pub fn blind_history_occurrence(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        identity: &CompositeCommitIdentity,
    ) -> Result<Option<[u8; 32]>, RuntimeWorldServiceDenial<WorldDurableMediumDenial>> {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(RuntimeWorldOwnerUnavailable::new)?;
        if !owner.is_available() || !owner.is_bootstrapped() {
            return Err(RuntimeWorldOwnerUnavailable::new().into());
        }
        owner
            .blind_history_occurrence(request, identity)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }

    /// Retain the exact performed publication against reclamation until the guard drops.
    pub fn protect_performed_publication(
        &self,
        identity: &CompositeCommitIdentity,
    ) -> Result<
        RuntimeWorldPerformedPublicationProtection,
        RuntimeWorldServiceDenial<CompositeHistoryCatalogDenial>,
    > {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(RuntimeWorldOwnerUnavailable::new)?;
        if !owner.is_available() || !owner.is_bootstrapped() {
            return Err(RuntimeWorldOwnerUnavailable::new().into());
        }
        owner
            .protect_performed_publication(identity)
            .map_err(RuntimeWorldServiceDenial::Denied)
    }
}
