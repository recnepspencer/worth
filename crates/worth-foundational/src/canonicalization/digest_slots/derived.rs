use super::admission::admitted_algorithm_clone;
use super::algorithm::CanonicalDigestAlgorithmMetadata;
use super::evidence::{CanonicalDigestDerivationInput, CanonicalDigestInputId};
use super::material::digest_input_id;
use super::resource_admission::{
    CanonicalDigestAdmissionStop, CanonicalDigestPreparationStop, CanonicalResourceAdmission,
};
use super::CanonicalDigestDerivationReadyArtifact;
use super::CanonicalDigestWorkEvidence;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalDerivedDigest {
    metadata: CanonicalDigestMetadata,
    value: CanonicalDigestValue,
}

impl CanonicalDerivedDigest {
    fn new(metadata: CanonicalDigestMetadata, value: CanonicalDigestValue) -> Self {
        Self { metadata, value }
    }

    pub fn metadata(&self) -> &CanonicalDigestMetadata {
        &self.metadata
    }

    pub fn value(&self) -> &CanonicalDigestValue {
        &self.value
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalDigestMetadata {
    algorithm: CanonicalDigestAlgorithmMetadata,
    input_id: CanonicalDigestInputId,
    entry_count: u32,
    work: CanonicalDigestWorkEvidence,
}

impl CanonicalDigestMetadata {
    fn new(
        algorithm: CanonicalDigestAlgorithmMetadata,
        input_id: CanonicalDigestInputId,
        entry_count: u32,
        work: CanonicalDigestWorkEvidence,
    ) -> Self {
        Self {
            algorithm,
            input_id,
            entry_count,
            work,
        }
    }

    pub fn algorithm(&self) -> &CanonicalDigestAlgorithmMetadata {
        &self.algorithm
    }

    pub fn input_id(&self) -> &CanonicalDigestInputId {
        &self.input_id
    }

    pub const fn entry_count(&self) -> u32 {
        self.entry_count
    }

    pub const fn work(&self) -> CanonicalDigestWorkEvidence {
        self.work
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalDigestValue {
    bytes: [u8; 32],
}

impl CanonicalDigestValue {
    fn new(bytes: [u8; 32]) -> Self {
        Self { bytes }
    }

    pub const fn bytes(&self) -> &[u8; 32] {
        &self.bytes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanonicalDigestDerivationDenial {
    UnsupportedAlgorithm,
    AllocationUnavailable,
    LengthOverflow,
    RuleVersionMismatch,
    InputDomainMismatch,
    InputShapeMismatch,
    EntryLimitExceeded { maximum: u32, actual: u32 },
    EncodedByteLimitExceeded { maximum: usize, attempted: usize },
}

impl std::fmt::Display for CanonicalDigestDerivationDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnsupportedAlgorithm => "The canonical digest algorithm is unsupported.",
            Self::AllocationUnavailable => "Canonical digest storage is unavailable.",
            Self::LengthOverflow => "Canonical digest length accounting overflowed.",
            Self::RuleVersionMismatch => "The canonical digest rule version mismatched.",
            Self::InputDomainMismatch => "The canonical digest input domain mismatched.",
            Self::InputShapeMismatch => "The canonical digest input shape mismatched.",
            Self::EntryLimitExceeded { .. } => "The canonical digest entry limit was exceeded.",
            Self::EncodedByteLimitExceeded { .. } => {
                "The canonical digest byte limit was exceeded."
            }
        })
    }
}

impl std::error::Error for CanonicalDigestDerivationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

pub fn derive_canonical_digest(
    ready: CanonicalDigestDerivationReadyArtifact,
) -> CanonicalDerivedDigest {
    derive_canonical_digest_admitted(ready, None)
        .expect("ordinary digest derivation has no resource-refusal port")
}

pub fn derive_canonical_digest_with_admission<Stop>(
    ready: CanonicalDigestDerivationReadyArtifact,
    admit: &mut impl FnMut(usize, usize) -> Result<(), Stop>,
) -> Result<CanonicalDerivedDigest, CanonicalDigestAdmissionStop<Stop>> {
    let mut refusal = None;
    let mut admission = |work, bytes| {
        admit(work, bytes).map_err(|stop| {
            refusal = Some(stop);
        })
    };
    let result = derive_canonical_digest_admitted(ready, Some(&mut admission));
    result.map_err(|stop| stop.preserve(refusal))
}

fn derive_canonical_digest_admitted(
    ready: CanonicalDigestDerivationReadyArtifact,
    mut admission: Option<&mut CanonicalResourceAdmission<'_>>,
) -> Result<CanonicalDerivedDigest, CanonicalDigestPreparationStop> {
    let (input, _proofs, _basis) = ready.into_parts().into_parts();
    debug_assert!(input.algorithm().id().is_sha256());
    let algorithm = admitted_algorithm_clone(input.algorithm(), admission.as_deref_mut())?;
    let input_id = digest_input_id(input.evidence(), admission)?;
    let value = CanonicalDigestValue::new(input.digest());
    let metadata = CanonicalDigestMetadata::new(
        algorithm,
        input_id,
        input.work().canonical_entry_count(),
        input.work(),
    );

    Ok(CanonicalDerivedDigest::new(metadata, value))
}

#[allow(dead_code)]
fn _input_type_is_owned(_: &CanonicalDigestDerivationInput) {}
