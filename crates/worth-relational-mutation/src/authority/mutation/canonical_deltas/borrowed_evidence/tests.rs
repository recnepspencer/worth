//! Owned ordinary evidence and borrowed original evidence share the same selector.
use super::super::patch_authority::{
    authoritative_patch_binding_evidence, borrowed_authoritative_patch_binding_evidence,
};
use super::*;
use worth_foundational::facade::AspectBinding;
use worth_foundational::facade::{
    aspects, validate_aspect_value, AspectContractRevision, AspectIdentity, FieldKey,
    ScalarAspectType,
};
use worth_proof::TransitionOutcome;
use worth_relational_contracts::internal_port::schema::data::aspect_contracts::lowered_plan::LoweredAspectContractBinding;
#[test]
fn borrowed_patch_selection_keeps_actual_value_and_ordinary_meaning() {
    let key = AspectKey::new("status").unwrap();
    let contract = aspects()
        .contract()
        .for_key(key.clone())
        .identified_by(AspectIdentity(1))
        .at_revision(AspectContractRevision(1))
        .scalar(ScalarAspectType::String);
    let binding = LoweredAspectContractBinding {
        contract: contract.clone(),
        target: AspectBinding::EntityField {
            field: FieldKey::new("status").unwrap(),
        },
    };
    let TransitionOutcome::Success(value) =
        validate_aspect_value(&contract, AspectValue::String("active".into()).into())
    else {
        panic!("valid value");
    };
    let TransitionOutcome::Success(patch) =
        worth_foundational::facade::AuthoritativeRecordAspectPatch::whole_aspect([value], [])
    else {
        panic!("valid patch");
    };
    let borrowed = borrowed_authoritative_patch_binding_evidence(
        &binding,
        RecordStructuralChange::Created,
        &patch,
    )
    .unwrap();
    let BorrowedAspectDeltaEvidence::AuthoritativePatch {
        operation: BorrowedPatchOperation::WholeAspectSet { value },
    } = borrowed
    else {
        panic!("set evidence");
    };
    assert!(std::ptr::eq(
        value,
        patch.whole_aspect_sets().next().unwrap().1
    ));
    assert_eq!(
        borrowed.into_owned(&key),
        authoritative_patch_binding_evidence(&binding, RecordStructuralChange::Created, &patch)
            .unwrap()
    );
}
