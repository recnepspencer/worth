use super::*;
use crate::facade::{
    BridgeSubscriptionCertificationComparisonPlan, BridgeSubscriptionCertificationComparisonReport,
};

#[test]
fn certification_comparison_reports_expected_rejection_with_precedence() {
    let mut left_inputs =
        active_source_inputs(SourceArtifactRole::Stable, SourceArtifactRole::Stable);
    left_inputs.push(source_artifact(
        crate::facade::BridgeSubscriptionSourceArtifactKind::BasisBinding,
        SourceArtifactRole::Left,
    ));
    let left = sealed_certification_bundle(left_inputs, false);
    let mut right_inputs =
        active_source_inputs(SourceArtifactRole::Divergent, SourceArtifactRole::Divergent);
    right_inputs.push(source_artifact(
        crate::facade::BridgeSubscriptionSourceArtifactKind::BasisBinding,
        SourceArtifactRole::Right,
    ));
    right_inputs.push(source_artifact(
        crate::facade::BridgeSubscriptionSourceArtifactKind::ActiveDelivery,
        SourceArtifactRole::Right,
    ));
    let right = sealed_certification_bundle(right_inputs, true);
    let plan = BridgeSubscriptionCertificationComparisonPlan::admit(
        crate::facade::BridgeSubscriptionCertificationComparisonRelationship::ExpectedRejection,
        Some(crate::facade::BridgeSubscriptionCertificationFailureBoundary::RegistryDrift),
        None,
    )
    .expect("expected rejection plan should admit with boundary");

    let report = BridgeSubscriptionCertificationComparisonReport::compare(plan, &left, &right);

    assert_eq!(
        report.outcome(),
        crate::facade::BridgeSubscriptionCertificationComparisonOutcome::RejectedAtExpectedBoundary
    );
    assert_eq!(
        report.primary_failure_boundary(),
        Some(crate::facade::BridgeSubscriptionCertificationFailureBoundary::RegistryDrift)
    );
    assert_eq!(
        report.primary_failure_precedence_stage(),
        Some(
            crate::facade::BridgeSubscriptionCertificationFailurePrecedenceStage::DeclarationOrRegistry
        )
    );
    assert!(report
        .suppressed_failure_boundaries()
        .contains(&crate::facade::BridgeSubscriptionCertificationFailureBoundary::BasisDrift));
    assert!(report.suppressed_failure_boundaries().contains(
        &crate::facade::BridgeSubscriptionCertificationFailureBoundary::DiagnosticsInfluence
    ));
    assert!(report.counters().failure_localization_count() > 0);
}
