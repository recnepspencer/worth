use worth_foundational::facade::{
    AspectMask, AspectValue, ContractValidatedAspectArtifact, ContractValidatedAspectValueView,
    ProjectionMask,
};
use worth_signal::facade::{
    resolve_signal_delta_threshold, InstalledSignalConditionDecision, SignalDeltaThresholdContract,
    SignalError,
};

use crate::conditional_execution::BridgeConditionalSemanticObservation;

pub(super) fn resolve(
    threshold: &SignalDeltaThresholdContract,
    observation: &BridgeConditionalSemanticObservation,
) -> Result<InstalledSignalConditionDecision, SignalError> {
    let value = |artifact| scalar_value(artifact, observation.projection_mask());
    let current = observation.current().ok_or_else(|| {
        SignalError::invalid_input("installed semantic threshold observed an absent current value")
    })?;
    resolve_signal_delta_threshold(
        threshold,
        observation.previous().map(value).transpose()?,
        value(current)?,
    )
}

fn scalar_value<'a>(
    artifact: &'a ContractValidatedAspectArtifact,
    projection: &AspectMask<ProjectionMask>,
) -> Result<&'a AspectValue, SignalError> {
    match artifact.payload().view() {
        ContractValidatedAspectValueView::Scalar(value) => Some(value),
        ContractValidatedAspectValueView::Struct(value) => match projection.paths() {
            [path] => match path.fields() {
                [field] => value.get(field),
                _ => None,
            },
            _ => None,
        },
    }
    .ok_or_else(|| {
        SignalError::invalid_input(
            "semantic threshold observation was not the admitted scalar projection",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::facade::{
        aspects, validate_aspect_value, AspectContractRevision, AspectIdentity, AspectKey,
        CanonicalFieldPath, ContractValidationInput, DeltaComparisonDomain, FieldKey,
        QuantityValueFamily, ScalarAspectType, StructAspectValue, ThresholdBoundary,
    };

    #[test]
    fn threshold_reads_the_admitted_field_of_the_previous_and_current_values() {
        let field = FieldKey::new("available").unwrap();
        let sibling = FieldKey::new("held").unwrap();
        let shape = aspects()
            .struct_fields()
            .required("available", ScalarAspectType::UInt64)
            .required("held", ScalarAspectType::UInt64)
            .finish()
            .unwrap();
        let contract = aspects()
            .contract()
            .for_key(AspectKey::new("balance").unwrap())
            .identified_by(AspectIdentity(1))
            .at_revision(AspectContractRevision(1))
            .struct_aspect(shape);
        let value = |available, held| {
            let row = StructAspectValue::new([
                (field.clone(), AspectValue::UInt64(available)),
                (sibling.clone(), AspectValue::UInt64(held)),
            ])
            .unwrap();
            validate_aspect_value(&contract, ContractValidationInput::Struct(row)).unwrap()
        };
        let projection = AspectMask::new([CanonicalFieldPath::single(field.clone())]);
        let observation = BridgeConditionalSemanticObservation::new(
            0,
            Some(value(10, 1)),
            Some(value(14, 999)),
            projection,
        );
        for (boundary, expected) in [
            (
                ThresholdBoundary::Inclusive,
                InstalledSignalConditionDecision::Eligible,
            ),
            (
                ThresholdBoundary::Exclusive,
                InstalledSignalConditionDecision::Suppressed,
            ),
        ] {
            let threshold = SignalDeltaThresholdContract::new(
                AspectValue::UInt64(4),
                "test.currency",
                QuantityValueFamily::Integer,
                DeltaComparisonDomain::AbsoluteDifference,
                boundary,
            );
            assert_eq!(resolve(&threshold, &observation).unwrap(), expected);
        }
    }
}
