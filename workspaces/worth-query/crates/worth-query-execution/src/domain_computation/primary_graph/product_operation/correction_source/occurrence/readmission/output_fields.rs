//! Reject retained material belonging to the retired inverse-undo format.
use super::Denial;
use crate::domain_computation::primary_graph::retained_correction::record::MaterialCapture;

pub(super) fn validate(capture: &MaterialCapture) -> Result<(), Denial> {
    if capture.output_fields.is_some() || capture.preimage.is_some() {
        return Err(Denial::SemanticMaterialUnavailable);
    }
    Ok(())
}
