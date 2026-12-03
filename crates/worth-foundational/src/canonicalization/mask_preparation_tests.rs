//! Mask canonical entries spell their contractual loci and values: a nested
//! path joins its keys with `.` after `{aspect}.{mode}.field`, and a whole
//! aspect mask is `{aspect}.{mode}.whole` with the value `whole`.
use super::*;
use crate::aspects::{CanonicalFieldPath, FieldKey};

fn spelled<Mode: DigestPreparationMaskMode>(mask: AspectMask<Mode>) -> Vec<(String, String)> {
    let version = CanonicalizationRuleVersion::new("mask-court").unwrap();
    let ready = match prepare_aspect_mask_for_canonical_basis(
        version,
        AspectKey::new("task.summary").unwrap(),
        mask,
    ) {
        TransitionOutcome::Success(ready) => ready,
        other => panic!("an admitted mask has canonical material: {other:?}"),
    };
    ready
        .payload()
        .entries()
        .iter()
        .map(|entry| match (entry.locus(), entry.value()) {
            (CanonicalBasisLocus::Named(locus), CanonicalBasisValue::ExactText(value)) => (
                locus.raw_text().unwrap().to_owned(),
                value.raw_text().unwrap().to_owned(),
            ),
            other => panic!("mask entries are named exact text: {other:?}"),
        })
        .collect()
}

fn key(text: &str) -> FieldKey {
    FieldKey::new(text).unwrap()
}

#[test]
fn mask_entries_spell_nested_paths_and_whole_aspects() {
    let nested = CanonicalFieldPath::new([key("owner"), key("name")]).unwrap();
    let pair = (
        "task.summary.mutation.field.owner.name".to_owned(),
        "owner.name".to_owned(),
    );
    assert_eq!(spelled(AspectMask::<MutationMask>::new([nested])), [pair]);
    let whole = (
        "task.summary.diagnostic.whole".to_owned(),
        "whole".to_owned(),
    );
    assert_eq!(
        spelled(AspectMask::<DiagnosticMask>::whole_aspect()),
        [whole]
    );
}
