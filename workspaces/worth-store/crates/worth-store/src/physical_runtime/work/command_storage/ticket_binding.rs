use super::PhysicalCommandArena;
use crate::physical_runtime::{
    PhysicalSignalAspectBindingDigest, PhysicalWorkConsumerHandle, PhysicalWorkIdentity,
    PhysicalWorkTicket,
};

impl PhysicalCommandArena {
    /// Binds the readiness ticket a runtime granted `identity`. A command
    /// keeps the first ticket it is bound to.
    pub(in crate::physical_runtime::work) fn bind_ticket(
        &self,
        identity: PhysicalWorkIdentity,
        ticket: PhysicalWorkTicket,
        route: PhysicalSignalAspectBindingDigest,
    ) -> bool {
        let shard = identity.operation().get() as usize % self.declared.len();
        let mut declared = self.declared[shard]
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(entry) = declared.get_mut(&identity) else {
            return false;
        };
        let consumer = PhysicalWorkConsumerHandle::new(identity, ticket, route);
        match entry.consumer {
            Some(bound) => bound == consumer,
            None => {
                entry.consumer = Some(consumer);
                true
            }
        }
    }
}
