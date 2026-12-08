use std::sync::{OnceLock, RwLock};

use worth_store_physical_format::store_namespace::StableStoreIdentity;

use super::{
    FilesystemBackendProfile, FilesystemMediaOwner, FilesystemQualificationMode,
    QualifiedMediaCapabilities, RootProfileQualificationBasis, RootProfileQualificationReport,
};

pub struct QualifiedFilesystemMedia {
    pub(super) owner: RwLock<Option<FilesystemMediaOwner>>,
    pub(super) release: OnceLock<super::OwnershipReleaseOutcome>,
    pub(super) counters: super::MediaCounterObserver,
    pub(super) mutation_owner: super::MutationOwnerObservation,
    pub(super) orders_operations_exactly: bool,
    pub(super) profile: FilesystemBackendProfile,
    pub(super) basis: RootProfileQualificationBasis,
    pub(super) capabilities: QualifiedMediaCapabilities,
    pub(super) execution_capability: crate::AdmittedBackendCapabilityWitness,
    pub(super) store_identity: super::namespace_identity_admission::AdmittedStoreIdentity,
    pub(super) mode: FilesystemQualificationMode,
    #[cfg(feature = "recovery-runtime-owner")]
    pub(crate) wal_observation_incarnations: std::sync::atomic::AtomicU64,
}

/// Move-only ownership of the qualified media transferred into Store serving.
#[cfg(any(test, feature = "store-runtime-owner"))]
pub struct ServingFilesystemMedia(std::sync::Arc<QualifiedFilesystemMedia>);

#[cfg(any(test, feature = "store-runtime-owner"))]
impl ServingFilesystemMedia {
    pub fn shared_view(&self) -> std::sync::Arc<QualifiedFilesystemMedia> {
        std::sync::Arc::clone(&self.0)
    }

    pub fn close(self) -> super::OwnershipReleaseOutcome {
        self.0.release_after_serving()
    }
}

#[cfg(any(test, feature = "store-runtime-owner"))]
impl std::ops::Deref for ServingFilesystemMedia {
    type Target = QualifiedFilesystemMedia;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg(any(test, feature = "store-runtime-owner"))]
impl Drop for ServingFilesystemMedia {
    fn drop(&mut self) {
        let _ = self.0.release_after_serving();
    }
}

impl QualifiedFilesystemMedia {
    #[cfg(any(test, feature = "store-runtime-owner"))]
    pub fn into_serving(self) -> ServingFilesystemMedia {
        ServingFilesystemMedia(std::sync::Arc::new(self))
    }

    pub(super) fn artifact_tree_owner(
        &self,
    ) -> Option<super::qualified_owner::QualifiedOwnerGuard<'_>> {
        super::qualified_owner::QualifiedOwnerGuard::try_acquire(&self.owner)
    }

    pub fn profile(&self) -> &FilesystemBackendProfile {
        &self.profile
    }

    pub fn basis(&self) -> &RootProfileQualificationBasis {
        &self.basis
    }

    pub fn qualification_report(&self) -> RootProfileQualificationReport {
        RootProfileQualificationReport::new(self.basis.binding().clone())
    }

    pub fn capabilities(&self) -> &QualifiedMediaCapabilities {
        &self.capabilities
    }

    /// Whether installed fault or pause rules are keyed to the exact sequence
    /// of this media's operations. A caller that may overlap independent
    /// effects runs them one at a time, in canonical order, while this holds.
    pub fn orders_operations_exactly(&self) -> bool {
        self.orders_operations_exactly
    }

    pub(super) const fn execution_capability(&self) -> &crate::AdmittedBackendCapabilityWitness {
        &self.execution_capability
    }

    /// Produces only a capability-kind claim for scheduler planning. This does
    /// not expose the media owner, mutation lease, or execution witness.
    #[cfg(feature = "store-runtime-owner")]
    pub fn scheduler_capability_claim(
        &self,
        kind: crate::BackendCapabilityKind,
        evidence: crate::CapabilityEvidenceClass,
    ) -> Result<crate::BackendCapabilityClaimWitness, crate::BackendCapabilityAdmissionDenial> {
        self.execution_capability.require(kind, evidence)
    }

    pub const fn store_identity(&self) -> StableStoreIdentity {
        self.store_identity.stable_identity()
    }

    /// Whether the identity record was already published when this lease admitted it.
    pub const fn store_identity_existed(&self) -> bool {
        self.store_identity.existed()
    }

    pub const fn mode(&self) -> FilesystemQualificationMode {
        self.mode
    }

    pub fn mutation_owner(&self) -> super::MutationOwnerObservation {
        self.mutation_owner
    }

    pub fn counters(&self) -> super::MediaCounterSnapshot {
        self.counters.snapshot()
    }

    #[cfg(feature = "certification-test-authority")]
    pub fn certification_fail_next_removal_directory_sync(&self) {
        if let Some(owner) = self.artifact_tree_owner() {
            owner.certification_fail_next_removal_directory_sync();
        }
    }

    pub fn counter_observer(&self) -> super::MediaCounterObserver {
        self.counters.clone()
    }

    #[cfg(feature = "certification-test-authority")]
    #[doc(hidden)]
    pub fn certification_confinement_probe(
        &self,
        _authority: super::CertificationMediaFaultAuthority,
        component: &str,
    ) -> Result<(), super::NamespaceConfinementDenial> {
        self.artifact_tree_owner()
            .ok_or_else(closed_confinement_denial)?
            .certification_confinement_probe(component)
    }

    #[cfg(feature = "certification-test-authority")]
    #[doc(hidden)]
    pub fn certification_staging_effect_probe(
        &self,
        _authority: super::CertificationMediaFaultAuthority,
        component: &str,
    ) -> super::CertificationConfinementEffect {
        match self.artifact_tree_owner() {
            Some(owner) => owner.certification_staging_effect_probe(component),
            None => {
                super::CertificationConfinementEffect::ComponentDenied(closed_confinement_denial())
            }
        }
    }

    pub fn close(self) -> super::OwnershipReleaseOutcome {
        self.release_after_serving()
    }

    // Store has already drained the executor and serving operations before
    // calling this. Recovery sees the same qualified media before admission.
    fn release_after_serving(&self) -> super::OwnershipReleaseOutcome {
        *self.release.get_or_init(|| self.take_owner().close())
    }

    fn take_owner(&self) -> FilesystemMediaOwner {
        // A waiting mutation may hold a read guard behind a streaming file's
        // reservation. Release those waiters before waiting for the write lock.
        self.artifact_tree_owner()
            .expect("the first release owns the qualified media")
            .stop_artifact_reservations();
        self.owner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .expect("the first release takes the qualified owner")
    }

    #[cfg(test)]
    pub(super) fn into_runtime_parts(
        self,
    ) -> (
        FilesystemMediaOwner,
        FilesystemBackendProfile,
        RootProfileQualificationBasis,
        QualifiedMediaCapabilities,
        StableStoreIdentity,
    ) {
        (
            self.owner.into_inner().unwrap().unwrap(),
            self.profile,
            self.basis,
            self.capabilities,
            self.store_identity.stable_identity(),
        )
    }
}

#[cfg(feature = "certification-test-authority")]
fn closed_confinement_denial() -> super::NamespaceConfinementDenial {
    super::NamespaceConfinementDenial::structural(
        super::NamespaceConfinementDenialKind::AuthorityMismatch,
    )
}
