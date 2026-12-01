//! The open request of a further recovery pass over the same root.
//!
//! One pass publishes one WAL-first root step; the later steps of the chain
//! were planned over the root that pass publishes. The facade runs the next
//! pass itself, so a hand-off never reaches serving while acknowledged WAL
//! groups remain unreplayed.

use std::path::PathBuf;

use worth_store::physical_runtime::{PhysicalRecoveryFreshnessPort, RecoveryMediaContinuation};

use super::{
    PhysicalRecoveryLimits, PhysicalRecoveryOpenRequest, PhysicalRecoveryPlatformAdmissionError,
    PhysicalRecoveryPlatformAuthority, PhysicalRecoveryStaticConfiguration,
};

/// How the first pass admitted binding freshness; later passes repeat it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContinuationFreshness {
    Production,
    #[cfg(any(test, feature = "certification-test-authority"))]
    Certification,
}

/// Everything a further pass needs to declare the request the first pass
/// declared, over a fresh qualification of the same root.
#[derive(Clone)]
pub(crate) struct RecoveryContinuation {
    pub(super) root: PathBuf,
    pub(super) configuration: PhysicalRecoveryStaticConfiguration,
    pub(super) limits: PhysicalRecoveryLimits,
    pub(super) media: RecoveryMediaContinuation,
    pub(super) freshness: ContinuationFreshness,
}

impl RecoveryContinuation {
    /// Qualifies the same root again and declares the next pass's request.
    pub(crate) fn request(
        &self,
    ) -> Result<PhysicalRecoveryOpenRequest, PhysicalRecoveryPlatformAdmissionError> {
        let media = self
            .media
            .requalify()
            .map_err(PhysicalRecoveryPlatformAdmissionError::BackendQualification)?;
        media
            .verify_root(&self.root)
            .map_err(PhysicalRecoveryPlatformAdmissionError::BackendQualification)?;
        let freshness = match self.freshness {
            ContinuationFreshness::Production => PhysicalRecoveryFreshnessPort::admit(&media),
            #[cfg(any(test, feature = "certification-test-authority"))]
            ContinuationFreshness::Certification => {
                PhysicalRecoveryFreshnessPort::admit_for_certification(&media)
            }
        }
        .ok_or(PhysicalRecoveryPlatformAdmissionError::FreshnessUnavailable)?;
        let authority = PhysicalRecoveryPlatformAuthority::from_qualified_media(
            self.root.clone(),
            self.configuration.clone(),
            self.limits,
            media,
            freshness,
            self.freshness,
        )?;
        let profile = authority.qualified_backend_profile().clone();
        Ok(PhysicalRecoveryOpenRequest::declare(
            self.root.clone(),
            self.configuration.clone(),
            profile,
            self.limits,
            authority,
        ))
    }
}
