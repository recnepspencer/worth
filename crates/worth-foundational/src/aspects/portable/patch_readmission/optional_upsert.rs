//! Resolve a readmitted field patch against an absent optional parent.
use super::{transition_value, PortableAspectReadmissionDenial as Denial};
use crate::aspects::{
    AuthoritativeRecordAspectPatch, ContractValidationInput, FieldLevelAspectPatch,
    StructAspectValue,
};

pub(super) fn promote(
    mut patch: FieldLevelAspectPatch,
) -> Result<AuthoritativeRecordAspectPatch, Denial> {
    if patch.field_sets.is_empty() {
        return Ok(AuthoritativeRecordAspectPatch::empty());
    }
    let sets = std::mem::take(&mut patch.field_sets);
    let value = StructAspectValue::from_sorted_fields(sets)
        .expect("field admission already proved strict field ordering");
    let contract = patch.contract();
    let validated = transition_value(
        crate::aspects::validate_aspect_value(contract, ContractValidationInput::Struct(value)),
        contract,
    )?;
    Ok(AuthoritativeRecordAspectPatch {
        whole_aspect_sets: Box::new([validated.into_parts().into_parts().0]),
        ..AuthoritativeRecordAspectPatch::empty()
    })
}
