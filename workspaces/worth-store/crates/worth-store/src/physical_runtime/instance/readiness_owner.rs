//! Synchronous readiness for admitted physical work.
//!
//! Readiness used to be a round trip to an embedded Signal runtime thread,
//! whose settlement bookkeeping could refuse a close it no longer recognized.
//! It is now a local grant: a work whose aspect binding is installed is ready
//! at once and receives a fresh ticket. Contention between ready work is
//! resolved by the blocking executor, never by readiness.
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::physical_runtime::{
    work::PhysicalWorkReadinessEvidence, AdmittedPhysicalWork, PhysicalSignalAspectBindingSet,
    PhysicalSignalProfileIdentity, PhysicalWorkPreEffectDenial, PhysicalWorkProfileDeclaration,
    PhysicalWorkTicket, ReadyPhysicalWork,
};

pub(in crate::physical_runtime) struct PhysicalWorkReadinessOwner {
    profile: PhysicalSignalProfileIdentity,
    bindings: Arc<PhysicalSignalAspectBindingSet>,
    next_ticket: AtomicU64,
}

impl PhysicalWorkReadinessOwner {
    pub(in crate::physical_runtime) fn install(profile: PhysicalWorkProfileDeclaration) -> Self {
        let bindings = Arc::new(PhysicalSignalAspectBindingSet::install(profile));
        Self {
            profile: bindings.profile(),
            bindings,
            next_ticket: AtomicU64::new(1),
        }
    }

    pub(in crate::physical_runtime) const fn profile(&self) -> PhysicalSignalProfileIdentity {
        self.profile
    }

    pub(in crate::physical_runtime) fn bindings(&self) -> Arc<PhysicalSignalAspectBindingSet> {
        Arc::clone(&self.bindings)
    }

    pub(in crate::physical_runtime) fn binding_observations(
        &self,
    ) -> Box<[crate::physical_runtime::PhysicalSignalAspectBindingObservation]> {
        self.bindings.observations()
    }

    /// Grants readiness to `admitted` when its aspect binding is installed.
    pub(in crate::physical_runtime) fn request(
        &self,
        admitted: AdmittedPhysicalWork,
    ) -> Result<ReadyPhysicalWork, PhysicalWorkPreEffectDenial> {
        let route = admitted.authority().binding();
        if !self
            .bindings
            .bindings()
            .iter()
            .any(|binding| binding.digest() == route)
        {
            return Err(PhysicalWorkPreEffectDenial::CapabilityAbsent);
        }
        Ok(ReadyPhysicalWork::new(
            admitted,
            PhysicalWorkReadinessEvidence {
                ticket: self.issue_ticket(),
            },
        ))
    }

    fn issue_ticket(&self) -> PhysicalWorkTicket {
        let serial = self.next_ticket.fetch_add(1, Ordering::Relaxed);
        PhysicalWorkTicket::new(NonZeroU64::new(serial).expect("ticket serials start at one"))
    }
}
