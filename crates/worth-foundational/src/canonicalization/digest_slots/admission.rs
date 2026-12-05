use worth_proof::{Artifact, AuthorityWitness, TransitionOutcome};

use super::super::basis::CanonicalBasisConstructionAuthority;
use super::super::{
    CanonicalBasisReadyArtifact, CanonicalBundleReadyArtifact,
    CanonicalDigestDerivationReadinessProofs, CanonicalDigestDerivationReady,
    CanonicalDigestInputShapeBound, CanonicalExportReadyArtifact, CanonicalRuleVersionBound,
};
use super::algorithm::{
    CanonicalDigestAlgorithmMetadata, CanonicalDomainBundleDigestAlgorithmSlot,
    CanonicalExportBundleDigestAlgorithmSlot, CanonicalSingleSequenceDigestAlgorithmSlot,
};
use super::derived::CanonicalDigestDerivationDenial;
use super::evidence::{
    CanonicalDigestBasisBundle, CanonicalDigestBasisSequence, CanonicalDigestDerivationInput,
    CanonicalDigestInputEvidence,
};
use super::material::stream_canonical_digest;
use super::resource_admission::{CanonicalDigestPreparationStop, CanonicalResourceAdmission};
use super::{CanonicalDigestWorkBudget, CanonicalDigestWorkEvidence};

pub type CanonicalDigestDerivationReadyArtifact = Artifact<
    CanonicalDigestDerivationReady,
    CanonicalDigestDerivationInput,
    CanonicalDigestDerivationReadinessProofs,
    worth_proof::FreshnessScopedBasis<
        worth_proof::CurrentValidity,
        worth_proof::AssumptionBasis<CanonicalDigestAlgorithmMetadata>,
    >,
>;

pub fn admit_canonical_sequence_digest_derivation(
    sequence: CanonicalBasisReadyArtifact,
    slot: CanonicalSingleSequenceDigestAlgorithmSlot,
) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial> {
    let (sequence, _proofs, _basis) = sequence.into_parts().into_parts();
    let evidence = CanonicalDigestInputEvidence::SingleSequence(
        CanonicalDigestBasisSequence::from_owned_sequence(sequence),
    );
    admit_canonical_digest_derivation(slot.into_metadata(), evidence, None)
}

pub fn admit_canonical_sequence_digest_derivation_with_budget(
    sequence: CanonicalBasisReadyArtifact,
    slot: CanonicalSingleSequenceDigestAlgorithmSlot,
    budget: CanonicalDigestWorkBudget,
) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial> {
    let (sequence, _proofs, _basis) = sequence.into_parts().into_parts();
    let evidence = CanonicalDigestInputEvidence::SingleSequence(
        CanonicalDigestBasisSequence::from_owned_sequence(sequence),
    );
    admit_canonical_digest_derivation(slot.into_metadata(), evidence, Some(budget))
}

pub fn admit_canonical_bundle_digest_derivation(
    bundle: CanonicalBundleReadyArtifact,
    slot: CanonicalDomainBundleDigestAlgorithmSlot,
) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial> {
    admit_canonical_bundle_digest_derivation_with_budget(
        bundle,
        slot,
        CanonicalDigestWorkBudget::standard(),
    )
}

pub fn admit_canonical_bundle_digest_derivation_with_budget(
    bundle: CanonicalBundleReadyArtifact,
    slot: CanonicalDomainBundleDigestAlgorithmSlot,
    budget: CanonicalDigestWorkBudget,
) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial> {
    let (bundle, _proofs, _basis) = bundle.into_parts().into_parts();
    let (version, sequences) = bundle.into_parts();
    let sequences = sequences
        .into_iter()
        .map(|ready| {
            let (sequence, _, _) = ready.into_parts().into_parts();
            CanonicalDigestBasisSequence::from_owned_sequence(sequence)
        })
        .collect();
    let evidence = CanonicalDigestInputEvidence::DomainBundle(CanonicalDigestBasisBundle::new(
        version, sequences,
    ));

    admit_canonical_digest_derivation(slot.into_metadata(), evidence, Some(budget))
}

pub fn admit_canonical_export_digest_derivation(
    export: CanonicalExportReadyArtifact,
    slot: CanonicalExportBundleDigestAlgorithmSlot,
) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial> {
    admit_canonical_export_digest_derivation_with_budget(
        export,
        slot,
        CanonicalDigestWorkBudget::standard(),
    )
}

pub fn admit_canonical_export_digest_derivation_with_budget(
    export: CanonicalExportReadyArtifact,
    slot: CanonicalExportBundleDigestAlgorithmSlot,
    budget: CanonicalDigestWorkBudget,
) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial> {
    let (export, _proofs, _basis) = export.into_parts().into_parts();
    let (version, sequences) = export.into_basis().into_parts();
    let sequences = sequences
        .into_iter()
        .map(CanonicalDigestBasisSequence::from_owned_export)
        .collect();
    let evidence = CanonicalDigestInputEvidence::ExportBundle(CanonicalDigestBasisBundle::new(
        version, sequences,
    ));

    admit_canonical_digest_derivation(slot.into_metadata(), evidence, Some(budget))
}

fn admit_canonical_digest_derivation(
    algorithm: CanonicalDigestAlgorithmMetadata,
    evidence: CanonicalDigestInputEvidence,
    budget: Option<CanonicalDigestWorkBudget>,
) -> TransitionOutcome<CanonicalDigestDerivationReadyArtifact, CanonicalDigestDerivationDenial> {
    match prepare_canonical_digest_derivation(algorithm, evidence, budget, None) {
        Ok(ready) => TransitionOutcome::success(ready),
        Err(CanonicalDigestPreparationStop::Derivation(denial)) => {
            TransitionOutcome::denied(denial)
        }
        Err(CanonicalDigestPreparationStop::AllocationUnavailable) => {
            TransitionOutcome::denied(CanonicalDigestDerivationDenial::AllocationUnavailable)
        }
        Err(CanonicalDigestPreparationStop::AccountingOverflow) => {
            TransitionOutcome::denied(CanonicalDigestDerivationDenial::LengthOverflow)
        }
        Err(CanonicalDigestPreparationStop::ResourceRefused) => {
            unreachable!("ordinary codec has no resource-refusal port")
        }
    }
}

pub(super) fn prepare_canonical_digest_derivation(
    algorithm: CanonicalDigestAlgorithmMetadata,
    evidence: CanonicalDigestInputEvidence,
    budget: Option<CanonicalDigestWorkBudget>,
    mut admission: Option<&mut CanonicalResourceAdmission<'_>>,
) -> Result<CanonicalDigestDerivationReadyArtifact, CanonicalDigestPreparationStop> {
    if let Some(admission) = admission.as_deref_mut() {
        let work = algorithm
            .id()
            .as_str()
            .len()
            .checked_add(algorithm.rule_version().as_str().len())
            .and_then(|work| work.checked_add(evidence.version().as_str().len()))
            .and_then(|work| {
                work.checked_add(match algorithm.input_domain() {
                    super::algorithm::CanonicalDigestInputDomain::Single(
                        super::super::CanonicalBasisDomain::Future(name),
                    ) => name.len(),
                    _ => 0,
                })
            })
            .and_then(|work| work.checked_add(5))
            .ok_or(CanonicalDigestPreparationStop::AccountingOverflow)?;
        admission(work, 0).map_err(|()| CanonicalDigestPreparationStop::ResourceRefused)?;
    }
    if !algorithm.id().is_supported() {
        return Err(CanonicalDigestPreparationStop::Derivation(
            CanonicalDigestDerivationDenial::UnsupportedAlgorithm,
        ));
    }
    if algorithm.rule_version() != evidence.version() {
        return Err(CanonicalDigestPreparationStop::Derivation(
            CanonicalDigestDerivationDenial::RuleVersionMismatch,
        ));
    }
    if algorithm.input_shape() != evidence.input_shape() {
        return Err(CanonicalDigestPreparationStop::Derivation(
            CanonicalDigestDerivationDenial::InputShapeMismatch,
        ));
    }
    if algorithm.input_domain() != evidence.input_domain() {
        return Err(CanonicalDigestPreparationStop::Derivation(
            CanonicalDigestDerivationDenial::InputDomainMismatch,
        ));
    }
    let entry_count = evidence.entry_count();
    if let Some(budget) = budget
        && entry_count > budget.maximum_entry_count()
    {
        return Err(CanonicalDigestPreparationStop::Derivation(
            CanonicalDigestDerivationDenial::EntryLimitExceeded {
                maximum: budget.maximum_entry_count(),
                actual: entry_count,
            },
        ));
    }
    let material = stream_canonical_digest(
        &algorithm,
        &evidence,
        budget.map(CanonicalDigestWorkBudget::maximum_encoded_bytes),
        admission.as_deref_mut(),
    )?;
    let work = CanonicalDigestWorkEvidence::new(entry_count, material.encoded_bytes(), 0);

    let authority =
        AuthorityWitness::from_authority_marker(CanonicalBasisConstructionAuthority::new());
    let proofs = CanonicalDigestDerivationReadinessProofs::new(
        worth_proof::Proof::<
            CanonicalDigestInputShapeBound,
            CanonicalBasisConstructionAuthority,
        >::from_authority_witness(&authority),
        worth_proof::Proof::<CanonicalRuleVersionBound, CanonicalBasisConstructionAuthority>::from_authority_witness(
            &authority,
        ),
    );
    let input = CanonicalDigestDerivationInput::new(
        admitted_algorithm_clone(&algorithm, admission)?,
        evidence,
        material.digest(),
        work,
    );

    Ok(Artifact::with_proofs_and_current_basis(
        input, proofs, algorithm, authority,
    ))
}

pub(super) fn admitted_algorithm_clone(
    algorithm: &CanonicalDigestAlgorithmMetadata,
    admission: Option<&mut CanonicalResourceAdmission<'_>>,
) -> Result<CanonicalDigestAlgorithmMetadata, CanonicalDigestPreparationStop> {
    if let Some(admission) = admission {
        let bytes = algorithm
            .id()
            .as_str()
            .len()
            .checked_add(algorithm.rule_version().as_str().len())
            .ok_or(CanonicalDigestPreparationStop::AccountingOverflow)?;
        let work = bytes
            .checked_add(2)
            .ok_or(CanonicalDigestPreparationStop::AccountingOverflow)?;
        admission(work, bytes).map_err(|()| CanonicalDigestPreparationStop::ResourceRefused)?;
    }
    Ok(algorithm.clone())
}

/// Hash the retained canonical sequence directly using the ordinary single
/// sequence grammar and budget. There is no second owner of its entries.
pub(in crate::canonicalization) fn sequence_sha256_with_budget(
    sequence: &CanonicalBasisReadyArtifact,
    budget: CanonicalDigestWorkBudget,
) -> Result<
    (
        worth_foundational_identities::facade::CanonicalDigestId,
        CanonicalDigestWorkEvidence,
    ),
    CanonicalDigestDerivationDenial,
> {
    let sequence = sequence.payload();
    let entry_count = sequence.cost().entry_count();
    let maximum = budget.maximum_entry_count();
    if entry_count > maximum {
        return Err(CanonicalDigestDerivationDenial::EntryLimitExceeded {
            maximum,
            actual: entry_count,
        });
    }
    let algorithm = CanonicalSingleSequenceDigestAlgorithmSlot::single_sequence(
        super::algorithm::CanonicalDigestAlgorithmId::sha256(),
        sequence.domain(),
        sequence.version().clone(),
    );
    let material = super::material::stream_canonical_sequence_digest(
        algorithm.metadata(),
        sequence,
        budget.maximum_encoded_bytes(),
    )
    .map_err(|stop| match stop {
        CanonicalDigestPreparationStop::Derivation(denial) => denial,
        CanonicalDigestPreparationStop::AccountingOverflow => {
            CanonicalDigestDerivationDenial::LengthOverflow
        }
        CanonicalDigestPreparationStop::AllocationUnavailable => {
            CanonicalDigestDerivationDenial::AllocationUnavailable
        }
        CanonicalDigestPreparationStop::ResourceRefused => {
            unreachable!("ordinary codec has no resource-refusal port")
        }
    })?;
    Ok((
        worth_foundational_identities::facade::CanonicalDigestId::new(material.digest()),
        CanonicalDigestWorkEvidence::new(entry_count, material.encoded_bytes(), 0),
    ))
}
