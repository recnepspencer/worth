use crate::domain_operation::{
    TemporalConditionSpec, WorthQueryArtifactPosture, WorthQueryArtifactReuseEquivalence,
    WorthQueryComparatorRequirement, WorthQueryConditionalNodeOutput,
    WorthQueryConditionalNodeRole, WorthQueryMaintenancePosture, WorthQueryOperationProjectionRole,
    WorthQueryOutputEquivalenceRequirement, WorthQueryOutputRelationship,
    WorthQueryPortableConditionalNodeDeclaration,
};

use super::*;

#[test]
fn wall_clock_binding_requires_the_declared_clock_posture() {
    let node = WorthQueryPortableConditionalNodeDeclaration::declare(
        "absolute",
        WorthQueryConditionalNodeRole::OperationGate,
    )
    .dependencies([])
    .outputs([WorthQueryConditionalNodeOutput::OperationOutput {
        projection_role: WorthQueryOperationProjectionRole::new("result").unwrap(),
    }])
    .required_context([])
    .temporal(
        TemporalConditionSpec::AtOrAfterNanoseconds(42),
        WorthQueryTemporalWake::WallClock,
    )
    .comparison(
        WorthQueryComparatorRequirement::FoundationalContractEquivalence,
        WorthQueryOutputEquivalenceRequirement::ExactCanonicalValue,
    )
    .artifact_policy(
        WorthQueryArtifactReuseEquivalence::NotReusable,
        WorthQueryMaintenancePosture::Temporal,
        WorthQueryArtifactPosture::Ephemeral,
    )
    .output_relationship(WorthQueryOutputRelationship::IsOperationOutput)
    .finish()
    .unwrap();
    validate_temporal_node(&node, WorthQueryTemporalWake::WallClock).unwrap();
    let denial = validate_temporal_node(&node, WorthQueryTemporalWake::MonotonicClock).unwrap_err();
    assert_eq!(
        denial.kind(),
        WorthQueryConditionalApplicationOperationDenialKind::ClockWakeMismatch
    );
    assert_eq!(denial.subject(), "absolute");
}
