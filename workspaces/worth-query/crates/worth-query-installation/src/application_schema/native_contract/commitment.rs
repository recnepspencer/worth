//! A fixed-width commitment to an exact canonical native aspect contract.
use worth_foundational::facade::{
    canonicalization, CanonicalBasisDomain, CanonicalBasisReadyArtifact,
    CanonicalDigestAlgorithmId, CanonicalDigestDerivationDenial, CanonicalDigestWorkBudget,
    CanonicalizationRuleVersion,
};
use worth_foundational_identities::facade::CanonicalDigestId;

use crate::canonical_work::WorthQueryCanonicalWorkEvidence;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CanonicalAspectContractCommitment {
    version: CanonicalizationRuleVersion,
    digest: CanonicalDigestId,
}

impl CanonicalAspectContractCommitment {
    pub(crate) fn derive(
        basis: &CanonicalBasisReadyArtifact,
    ) -> Result<(Self, WorthQueryCanonicalWorkEvidence), CanonicalDigestDerivationDenial> {
        if basis.payload().domain() != CanonicalBasisDomain::AspectContract {
            return Err(CanonicalDigestDerivationDenial::InputDomainMismatch);
        }
        // Catalog callers have already admitted the complete sequence.
        // Hashing streams that material with fixed framing under the
        // catalog's existing admission policy.
        let budget = CanonicalDigestWorkBudget::new(u32::MAX, usize::MAX)
            .expect("the representable canonical budget is nonzero");
        let digest = canonicalization().digest();
        let ready = digest
            .for_sequence_with_budget(basis.clone(), CanonicalDigestAlgorithmId::sha256(), budget)
            .into_result()?;
        let derived = digest.derive(ready);
        Ok((
            Self {
                version: basis.payload().version().clone(),
                digest: CanonicalDigestId::new(*derived.value().bytes()),
            },
            WorthQueryCanonicalWorkEvidence::one_digest(derived.metadata().work()),
        ))
    }

    pub(crate) fn version(&self) -> &str {
        self.version.as_str()
    }

    pub(crate) const fn digest(&self) -> CanonicalDigestId {
        self.digest
    }
}
