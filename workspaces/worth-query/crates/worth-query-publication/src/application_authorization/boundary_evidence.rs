use sha2::{Digest, Sha256};
use worth_foundational::facade::{
    boundary_evidence, BoundaryArtifactField, BoundaryArtifactLocator,
    FoundationalBoundaryEvidenceFreshnessPosture, FoundationalBoundaryEvidenceProvenanceArtifact,
    FoundationalBoundaryEvidenceProvenanceConstructionDenial,
    FoundationalBoundaryEvidenceSourceBasis, FoundationalDiagnosticMaterializationDenial,
    FoundationalProfileProgressionDenial,
};
use worth_foundational_identities::facade::BoundaryArtifactId;
use worth_proof::TransitionOutcome;
pub(super) mod profile;
#[cfg(test)]
mod tests;

pub use profile::{
    WorthQueryApplicationAuthorizationProfileStage,
    WorthQueryApplicationAuthorizationPublicationProfile,
};

#[derive(Clone, Copy)]
pub(super) struct WorthQueryApplicationAuthorizationBoundaryIdentity {
    locator: BoundaryArtifactLocator,
}

impl WorthQueryApplicationAuthorizationBoundaryIdentity {
    pub(super) fn from_closed_publication(
        family: &'static str,
        axes: &[String],
        profile: WorthQueryApplicationAuthorizationPublicationProfile,
    ) -> Self {
        let mut digest = Sha256::new();
        append_identity_axis(&mut digest, b"worth.query.publication.authorization.v1");
        append_identity_axis(&mut digest, family.as_bytes());
        for axis in axes {
            append_identity_axis(&mut digest, axis.as_bytes());
        }
        append_profile(&mut digest, profile);
        let digest = digest.finalize();
        let mut prefix = [0_u8; 8];
        prefix.copy_from_slice(&digest[..8]);
        let identity = u64::from_be_bytes(prefix).max(1);
        Self {
            locator: BoundaryArtifactLocator::new(
                BoundaryArtifactId::new(identity),
                BoundaryArtifactField::Payload,
            ),
        }
    }

    pub(super) const fn artifact_id(self) -> BoundaryArtifactId {
        self.locator.artifact_id()
    }

    pub(super) const fn locator(self) -> BoundaryArtifactLocator {
        self.locator
    }
}

fn append_identity_axis(digest: &mut Sha256, value: &[u8]) {
    digest.update((value.len() as u64).to_be_bytes());
    digest.update(value);
}

fn append_profile(
    digest: &mut Sha256,
    profile: WorthQueryApplicationAuthorizationPublicationProfile,
) {
    for profile in [
        profile.requested(),
        profile.admitted(),
        profile.materialized(),
    ] {
        append_identity_axis(digest, profile_axis(profile).as_bytes());
    }
}

fn profile_axis(profile: worth_foundational::facade::FoundationalProfileSet) -> String {
    use worth_foundational::facade::{
        AdmissionReadinessProfile as Admission, CertificationPostureProfile as Certification,
        CompatibilityPostureProfile as Compatibility, DiagnosticRichnessProfile as Diagnostic,
        RetentionDeliveryProfile as Retention, SupportPostureProfile as Support,
    };
    let diagnostic = match profile.diagnostic_richness() {
        Diagnostic::OperationalMinimal => "operational-minimal",
        Diagnostic::Standard => "standard",
        Diagnostic::Forensic => "forensic",
    };
    let support = match profile.support_posture() {
        Support::InternalOnly => "internal-only",
        Support::SupportReady => "support-ready",
        Support::CertificationReady => "certification-ready",
    };
    let compatibility = match profile.compatibility_posture() {
        Compatibility::NativeOnly => "native-only",
        Compatibility::CompatibilityLowered => "compatibility-lowered",
        Compatibility::CompatibilityRequired => "compatibility-required",
    };
    let admission = match profile.admission_readiness() {
        Admission::CandidateOnly => "candidate-only",
        Admission::Admitted => "admitted",
        Admission::ProductionGateReady => "production-gate-ready",
    };
    let retention = match profile.retention_delivery() {
        Retention::Ephemeral => "ephemeral",
        Retention::Retained => "retained",
        Retention::Durable => "durable",
    };
    let certification = match profile.certification_posture() {
        Certification::Uncertified => "uncertified",
        Certification::EvidenceBacked => "evidence-backed",
        Certification::ProductionCertified => "production-certified",
    };
    format!("{diagnostic}/{support}/{compatibility}/{admission}/{retention}/{certification}")
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationAuthorizationPublicationDenial {
    OutcomeNotPublishable,
    ProfileAdmission(FoundationalProfileProgressionDenial),
    ProfileMaterialization(FoundationalProfileProgressionDenial),
    Diagnostic(FoundationalDiagnosticMaterializationDenial),
    Provenance(FoundationalBoundaryEvidenceProvenanceConstructionDenial),
}

pub(super) fn current_provenance(
    identity: WorthQueryApplicationAuthorizationBoundaryIdentity,
) -> Result<
    FoundationalBoundaryEvidenceProvenanceArtifact,
    WorthQueryApplicationAuthorizationPublicationDenial,
> {
    match boundary_evidence()
        .provenance()
        .current(FoundationalBoundaryEvidenceSourceBasis::boundary_artifact(
            identity.locator(),
        ))
        .with_freshness(FoundationalBoundaryEvidenceFreshnessPosture::FreshRetained)
    {
        TransitionOutcome::Success(provenance) => Ok(provenance),
        TransitionOutcome::Denied(denial) => {
            Err(WorthQueryApplicationAuthorizationPublicationDenial::Provenance(denial))
        }
        _ => unreachable!("Foundational provenance construction has no nonterminal outcome"),
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryApplicationAuthorizationPublicationDenial, "query.authorization.publication", "Authorization evidence could not be published.",
    match {
        Self::OutcomeNotPublishable => (InvalidInput),
        Self::ProfileAdmission(_) | Self::ProfileMaterialization(_) | Self::Diagnostic(_) | Self::Provenance(_) => (Defect),
    }
);
