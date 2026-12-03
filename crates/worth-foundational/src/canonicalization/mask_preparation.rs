use worth_proof::{Artifact, TransitionOutcome};

use crate::aspects::{AspectKey, AspectMask, DiagnosticMask, MutationMask, ProjectionMask};

use super::{
    prepare_canonical_basis_sequence, CanonicalBasisDomain, CanonicalBasisEntry,
    CanonicalBasisEntryKind, CanonicalBasisLocus, CanonicalBasisReadyArtifact, CanonicalBasisValue,
    CanonicalDigestMaskMode, CanonicalDigestPreparationEntry, CanonicalizationRuleVersion,
    DigestPreparationReadyAspectMask, DigestPreparationReadyAspectMaskArtifact,
};

pub trait DigestPreparationMaskMode: sealed::DigestPreparationMaskModeSeal {
    fn digest_mask_mode() -> CanonicalDigestMaskMode;
}

impl DigestPreparationMaskMode for ProjectionMask {
    fn digest_mask_mode() -> CanonicalDigestMaskMode {
        CanonicalDigestMaskMode::Projection
    }
}

impl DigestPreparationMaskMode for MutationMask {
    fn digest_mask_mode() -> CanonicalDigestMaskMode {
        CanonicalDigestMaskMode::Mutation
    }
}

impl DigestPreparationMaskMode for DiagnosticMask {
    fn digest_mask_mode() -> CanonicalDigestMaskMode {
        CanonicalDigestMaskMode::Diagnostic
    }
}

mod sealed {
    use crate::aspects::{DiagnosticMask, MutationMask, ProjectionMask};

    pub trait DigestPreparationMaskModeSeal {}

    impl DigestPreparationMaskModeSeal for ProjectionMask {}
    impl DigestPreparationMaskModeSeal for MutationMask {}
    impl DigestPreparationMaskModeSeal for DiagnosticMask {}
}

pub fn prepare_aspect_mask_for_digest<Mode>(
    aspect_key: AspectKey,
    mask: AspectMask<Mode>,
) -> TransitionOutcome<DigestPreparationReadyAspectMaskArtifact<Mode>>
where
    Mode: DigestPreparationMaskMode,
{
    let basis = digest_basis_for_aspect_mask(&aspect_key, &mask);

    TransitionOutcome::success(Artifact::new(DigestPreparationReadyAspectMask::new(
        aspect_key, mask, basis,
    )))
}

pub fn aspect_mask_digest_preparation_basis<Mode>(
    ready: &DigestPreparationReadyAspectMaskArtifact<Mode>,
) -> &[CanonicalDigestPreparationEntry] {
    ready.payload().basis()
}

pub fn prepare_aspect_mask_for_canonical_basis<Mode>(
    version: CanonicalizationRuleVersion,
    aspect_key: AspectKey,
    mask: AspectMask<Mode>,
) -> TransitionOutcome<CanonicalBasisReadyArtifact, super::CanonicalBasisConstructionDenial>
where
    Mode: DigestPreparationMaskMode,
{
    prepare_canonical_basis_sequence(
        version,
        CanonicalBasisDomain::AspectMask,
        canonical_basis_for_aspect_mask(&aspect_key, &mask),
    )
}

fn canonical_basis_for_aspect_mask<Mode>(
    aspect_key: &AspectKey,
    mask: &AspectMask<Mode>,
) -> Vec<CanonicalBasisEntry>
where
    Mode: DigestPreparationMaskMode,
{
    digest_basis_for_aspect_mask(aspect_key, mask)
        .into_iter()
        .map(canonical_entry_for_mask_digest_entry)
        .collect()
}

fn digest_basis_for_aspect_mask<Mode>(
    aspect_key: &AspectKey,
    mask: &AspectMask<Mode>,
) -> Vec<CanonicalDigestPreparationEntry>
where
    Mode: DigestPreparationMaskMode,
{
    let mode = Mode::digest_mask_mode();
    if mask.is_whole_aspect() {
        return vec![CanonicalDigestPreparationEntry::MaskWholeAspect {
            key: aspect_key.clone(),
            mode,
        }];
    }

    mask.paths()
        .iter()
        .cloned()
        .map(|path| CanonicalDigestPreparationEntry::MaskFieldPath {
            key: aspect_key.clone(),
            mode,
            path,
        })
        .collect()
}

fn canonical_entry_for_mask_digest_entry(
    entry: CanonicalDigestPreparationEntry,
) -> CanonicalBasisEntry {
    match entry {
        CanonicalDigestPreparationEntry::MaskWholeAspect { key, mode } => mask_entry(
            mask_locus(&key, mode, &["whole"]),
            CanonicalBasisValue::ExactText("whole".into()),
        ),
        CanonicalDigestPreparationEntry::MaskFieldPath { key, mode, path } => {
            let path_text = dotted_path_text(path.fields());
            mask_entry(
                mask_locus(&key, mode, &["field", &path_text]),
                CanonicalBasisValue::ExactText(path_text.into()),
            )
        }
        _ => unreachable!("mask canonical basis only consumes mask digest entries"),
    }
}

fn mask_entry(locus: String, value: CanonicalBasisValue) -> CanonicalBasisEntry {
    CanonicalBasisEntry::new(
        CanonicalBasisDomain::AspectMask,
        CanonicalBasisLocus::Named(locus.into()),
        CanonicalBasisEntryKind::Mask,
        value,
    )
}

/// `{aspect}.{mode}` followed by `.{part}` for each part, built in one
/// exactly sized buffer.
fn mask_locus(aspect_key: &AspectKey, mode: CanonicalDigestMaskMode, parts: &[&str]) -> String {
    let mode = digest_mask_mode_name(mode);
    let mut locus = String::with_capacity(
        aspect_key.as_str().len()
            + 1
            + mode.len()
            + parts.iter().map(|part| 1 + part.len()).sum::<usize>(),
    );
    locus.push_str(aspect_key.as_str());
    locus.push('.');
    locus.push_str(mode);
    for part in parts {
        locus.push('.');
        locus.push_str(part);
    }
    locus
}

/// Field keys joined by `.`, built in one exactly sized buffer.
fn dotted_path_text(fields: &[crate::aspects::FieldKey]) -> String {
    let mut text = String::with_capacity(
        fields
            .iter()
            .map(|field| field.as_str().len() + 1)
            .sum::<usize>()
            .saturating_sub(1),
    );
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            text.push('.');
        }
        text.push_str(field.as_str());
    }
    text
}

fn digest_mask_mode_name(mode: CanonicalDigestMaskMode) -> &'static str {
    match mode {
        CanonicalDigestMaskMode::Projection => "projection",
        CanonicalDigestMaskMode::Mutation => "mutation",
        CanonicalDigestMaskMode::Diagnostic => "diagnostic",
    }
}

#[cfg(test)]
#[path = "mask_preparation_tests.rs"]
mod tests;
