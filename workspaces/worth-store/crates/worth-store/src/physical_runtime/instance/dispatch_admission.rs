//! Store-owned dispatch admission from qualified media evidence.
//!
//! The owner holds the backend capability claims the instance's media
//! qualified at open and the instance executor every dispatched effect and
//! maintenance pass shares. Admission lowers ready work onto its route; it
//! never reserves capacity, paces background work or refuses for contention.
//! The executor's fair permit gate and artifact locks are the only I/O
//! admission and concurrency authority, and they wait instead of refusing.
use std::num::NonZeroUsize;
use std::sync::Arc;

#[cfg(feature = "recovery-runtime-owner")]
use worth_store_physical_backend::AdmittedRecoveryFilesystemMedia;
use worth_store_physical_backend::{
    BackendCapabilityAdmissionDenial, BackendCapabilityClaimWitness, CapabilityEvidenceClass,
    QualifiedFilesystemMedia,
};

use crate::physical_runtime::executor::{IoPermitGateLimits, PhysicalExecutor};
use crate::physical_runtime::work::{
    admit_dispatch, PhysicalBackendRequirement, PhysicalDispatchDenial, PhysicalDispatchRoute,
};
use crate::physical_runtime::{ReadyPhysicalWork, ResourceAdmittedPhysicalWork};

#[derive(Clone)]
pub(in crate::physical_runtime) struct PhysicalDispatchAdmissionOwner {
    buffered_file: BackendCapabilityClaimWitness,
    fsync: BackendCapabilityClaimWitness,
    directory_sync: BackendCapabilityClaimWitness,
    durable_rename: BackendCapabilityClaimWitness,
    semantic_bytes: u64,
    executor: Arc<PhysicalExecutor>,
}

impl PhysicalDispatchAdmissionOwner {
    pub(super) fn new(
        media: &QualifiedFilesystemMedia,
        capacity: crate::physical_runtime::PhysicalWorkCapacity,
    ) -> Result<Self, BackendCapabilityAdmissionDenial> {
        Self::from_claims(
            |requirement| {
                media.scheduler_capability_claim(
                    requirement.capability_kind(),
                    requirement.required_evidence(),
                )
            },
            capacity,
        )
    }

    #[cfg(feature = "recovery-runtime-owner")]
    pub(in crate::physical_runtime) fn new_recovery(
        media: &AdmittedRecoveryFilesystemMedia,
        capacity: crate::physical_runtime::PhysicalWorkCapacity,
    ) -> Result<Self, BackendCapabilityAdmissionDenial> {
        Self::from_claims(
            |requirement| {
                media.scheduler_capability_claim(
                    requirement.capability_kind(),
                    requirement.required_evidence(),
                )
            },
            capacity,
        )
    }

    fn from_claims(
        claim: impl Fn(
            PhysicalBackendRequirement,
        )
            -> Result<BackendCapabilityClaimWitness, BackendCapabilityAdmissionDenial>,
        capacity: crate::physical_runtime::PhysicalWorkCapacity,
    ) -> Result<Self, BackendCapabilityAdmissionDenial> {
        let qualified = |requirement| qualify(requirement, claim(requirement)?);
        Ok(Self {
            buffered_file: qualified(PhysicalBackendRequirement::BufferedFile)?,
            fsync: qualified(PhysicalBackendRequirement::Fsync)?,
            directory_sync: qualified(PhysicalBackendRequirement::DirectorySync)?,
            durable_rename: qualified(PhysicalBackendRequirement::DurableRename)?,
            semantic_bytes: u64::try_from(capacity.total_semantic_bytes()).unwrap_or(u64::MAX),
            executor: instance_executor(capacity),
        })
    }

    /// The instance executor every physical effect and maintenance pass of
    /// this instance shares.
    pub(in crate::physical_runtime) fn executor(&self) -> &Arc<PhysicalExecutor> {
        &self.executor
    }

    /// The semantic bytes the admitted profile lets the instance hold at
    /// once; one durability group never accounts more.
    pub(in crate::physical_runtime) const fn semantic_byte_limit(&self) -> u64 {
        self.semantic_bytes
    }

    /// Admits `ready` along `route`.
    pub(in crate::physical_runtime) fn admit(
        &self,
        ready: ReadyPhysicalWork,
        route: PhysicalDispatchRoute,
    ) -> Result<ResourceAdmittedPhysicalWork, PhysicalDispatchDenial> {
        let requirement = route.requirement();
        admit_dispatch(ready, route, (requirement, self.claim(requirement)))
    }

    const fn claim(
        &self,
        requirement: PhysicalBackendRequirement,
    ) -> BackendCapabilityClaimWitness {
        match requirement {
            PhysicalBackendRequirement::BufferedFile => self.buffered_file,
            PhysicalBackendRequirement::Fsync => self.fsync,
            PhysicalBackendRequirement::DirectorySync => self.directory_sync,
            PhysicalBackendRequirement::DurableRename => self.durable_rename,
        }
    }
}

/// Refuses a claim of another capability or weaker evidence than the
/// requirement names.
fn qualify(
    requirement: PhysicalBackendRequirement,
    claim: BackendCapabilityClaimWitness,
) -> Result<BackendCapabilityClaimWitness, BackendCapabilityAdmissionDenial> {
    let required: CapabilityEvidenceClass = requirement.required_evidence();
    if claim.kind() == requirement.capability_kind() && claim.evidence_class().satisfies(required) {
        Ok(claim)
    } else {
        Err(BackendCapabilityAdmissionDenial::EvidenceClassTooWeak {
            required,
            actual: claim.evidence_class(),
        })
    }
}

/// An executor whose gate admits as many concurrent effects as the profile
/// admits commands, at most half of them background.
fn instance_executor(
    capacity: crate::physical_runtime::PhysicalWorkCapacity,
) -> Arc<PhysicalExecutor> {
    let total = NonZeroUsize::new(capacity.commands()).unwrap_or(NonZeroUsize::MIN);
    let background = NonZeroUsize::new(total.get().div_ceil(2)).unwrap_or(NonZeroUsize::MIN);
    Arc::new(PhysicalExecutor::new(IoPermitGateLimits::new(
        total, background,
    )))
}
