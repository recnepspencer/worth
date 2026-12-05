use worth_proof::TransitionOutcome;

use super::super::{
    admit_canonical_bundle_digest_derivation, admit_canonical_bundle_digest_derivation_with_budget,
    admit_canonical_export_digest_derivation, admit_canonical_export_digest_derivation_with_budget,
    admit_canonical_sequence_digest_derivation,
    admit_canonical_sequence_digest_derivation_with_budget, derive_canonical_digest,
    CanonicalBasisReadyArtifact, CanonicalBundleReadyArtifact, CanonicalDerivedDigest,
    CanonicalDigestAlgorithmId, CanonicalDigestDerivationDenial,
    CanonicalDigestDerivationReadyArtifact, CanonicalDigestWorkBudget,
    CanonicalExportReadyArtifact,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CanonicalDigestFrontDoor;

impl CanonicalDigestFrontDoor {
    pub fn derive_with_admission<Stop>(
        self,
        ready: CanonicalDigestDerivationReadyArtifact,
        admit: &mut impl FnMut(usize, usize) -> Result<(), Stop>,
    ) -> Result<CanonicalDerivedDigest, super::super::CanonicalDigestAdmissionStop<Stop>> {
        super::super::derive_canonical_digest_with_admission(ready, admit)
    }

    /// Runs the ordinary grammar with before-allocation resource admission.
    pub fn for_sequence_with_admission<Stop>(
        self,
        sequence: CanonicalBasisReadyArtifact,
        algorithm_id: CanonicalDigestAlgorithmId,
        budget: CanonicalDigestWorkBudget,
        admit: &mut impl FnMut(usize, usize) -> Result<(), Stop>,
    ) -> Result<
        CanonicalDigestDerivationReadyArtifact,
        super::super::CanonicalDigestAdmissionStop<Stop>,
    > {
        super::super::digest_slots::prepare_sequence_with_admission(
            sequence,
            algorithm_id,
            budget,
            admit,
        )
    }

    pub fn for_sequence(
        self,
        sequence: CanonicalBasisReadyArtifact,
        algorithm_id: CanonicalDigestAlgorithmId,
    ) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial>
    {
        let slot = super::super::CanonicalSingleSequenceDigestAlgorithmSlot::single_sequence(
            algorithm_id,
            sequence.payload().domain(),
            sequence.payload().version().clone(),
        );
        admit_canonical_sequence_digest_derivation(sequence, slot)
    }

    pub fn for_sequence_with_budget(
        self,
        sequence: CanonicalBasisReadyArtifact,
        algorithm_id: CanonicalDigestAlgorithmId,
        budget: CanonicalDigestWorkBudget,
    ) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial>
    {
        let slot = super::super::CanonicalSingleSequenceDigestAlgorithmSlot::single_sequence(
            algorithm_id,
            sequence.payload().domain(),
            sequence.payload().version().clone(),
        );
        admit_canonical_sequence_digest_derivation_with_budget(sequence, slot, budget)
    }

    pub fn for_bundle(
        self,
        bundle: CanonicalBundleReadyArtifact,
        algorithm_id: CanonicalDigestAlgorithmId,
    ) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial>
    {
        let slot = super::super::CanonicalDomainBundleDigestAlgorithmSlot::domain_bundle(
            algorithm_id,
            bundle.payload().version().clone(),
        );
        admit_canonical_bundle_digest_derivation(bundle, slot)
    }

    pub fn for_bundle_with_budget(
        self,
        bundle: CanonicalBundleReadyArtifact,
        algorithm_id: CanonicalDigestAlgorithmId,
        budget: CanonicalDigestWorkBudget,
    ) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial>
    {
        let slot = super::super::CanonicalDomainBundleDigestAlgorithmSlot::domain_bundle(
            algorithm_id,
            bundle.payload().version().clone(),
        );
        admit_canonical_bundle_digest_derivation_with_budget(bundle, slot, budget)
    }

    pub fn for_export(
        self,
        export: CanonicalExportReadyArtifact,
        algorithm_id: CanonicalDigestAlgorithmId,
    ) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial>
    {
        let slot = super::super::CanonicalExportBundleDigestAlgorithmSlot::export_bundle(
            algorithm_id,
            export.payload().bundle().version().clone(),
        );
        admit_canonical_export_digest_derivation(export, slot)
    }

    pub fn for_export_with_budget(
        self,
        export: CanonicalExportReadyArtifact,
        algorithm_id: CanonicalDigestAlgorithmId,
        budget: CanonicalDigestWorkBudget,
    ) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial>
    {
        let slot = super::super::CanonicalExportBundleDigestAlgorithmSlot::export_bundle(
            algorithm_id,
            export.payload().bundle().version().clone(),
        );
        admit_canonical_export_digest_derivation_with_budget(export, slot, budget)
    }

    pub fn sequence_sha256_with_budget(
        self,
        sequence: &CanonicalBasisReadyArtifact,
        budget: CanonicalDigestWorkBudget,
    ) -> Result<
        (
            worth_foundational_identities::facade::CanonicalDigestId,
            crate::canonicalization::CanonicalDigestWorkEvidence,
        ),
        CanonicalDigestDerivationDenial,
    > {
        super::super::digest_slots::sequence_sha256_with_budget(sequence, budget)
    }

    /// Project the digest and work from admitted material when the caller
    /// already retains the canonical basis and needs no input description.
    pub fn value_with_work(
        self,
        ready: CanonicalDigestDerivationReadyArtifact,
    ) -> (
        worth_foundational_identities::facade::CanonicalDigestId,
        crate::canonicalization::CanonicalDigestWorkEvidence,
    ) {
        let input = ready.payload();
        (
            worth_foundational_identities::facade::CanonicalDigestId::new(input.digest()),
            input.work(),
        )
    }

    pub fn derive(self, ready: CanonicalDigestDerivationReadyArtifact) -> CanonicalDerivedDigest {
        derive_canonical_digest(ready)
    }
}
