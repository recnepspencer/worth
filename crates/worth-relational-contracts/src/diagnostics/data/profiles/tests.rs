use super::*;
use crate::diagnostics::data::{
    DeterminismExpectation, DiagnosticCode, RelationalDiagnosticFields, RelationalDiagnosticValue,
    RelationalDiagnosticsEntry,
};

#[test]
fn diagnostics_profile_classifies_delivery_classes_explicitly() {
    let profile = RelationalDiagnosticsProfile::default();

    assert_eq!(
        profile.delivery_class(
            DiagnosticsScope::Transaction,
            DiagnosticsArtifactKind::MinimalSummary,
        ),
        DiagnosticsDeliveryClass::MustBeHot
    );
    assert_eq!(
        profile.delivery_class(
            DiagnosticsScope::History,
            DiagnosticsArtifactKind::DetailedTrace,
        ),
        DiagnosticsDeliveryClass::CanDefer
    );
    assert_eq!(
        profile.delivery_class(
            DiagnosticsScope::Replay,
            DiagnosticsArtifactKind::Comparison,
        ),
        DiagnosticsDeliveryClass::ReconstructableFromReplay
    );
}

#[test]
fn diagnostics_profile_suppresses_optional_artifacts_when_disabled() {
    let profile = RelationalDiagnosticsProfile {
        capture_failures: false,
        capture_rollbacks: false,
        capture_comparisons: false,
        detailed_traces_enabled: false,
        collect_all_invariant_failures: false,
        max_entries_per_artifact: 0,
        allow_deferred_hot_artifacts: false,
        allow_reconstructable_hot_artifacts: false,
    };

    assert!(profile.should_capture_artifact(
        DiagnosticsScope::Transaction,
        DiagnosticsArtifactKind::MinimalSummary,
    ));
    assert!(!profile.should_capture_artifact(
        DiagnosticsScope::History,
        DiagnosticsArtifactKind::DetailedTrace,
    ));
    assert!(!profile.should_capture_artifact(
        DiagnosticsScope::Replay,
        DiagnosticsArtifactKind::Comparison,
    ));
    assert!(!profile.should_capture_artifact(
        DiagnosticsScope::Invariant,
        DiagnosticsArtifactKind::Failure,
    ));
    assert_eq!(
        profile.max_entries_for(
            DiagnosticsScope::Transaction,
            DiagnosticsArtifactKind::MinimalSummary,
        ),
        1
    );
}

#[test]
fn diagnostics_profile_exposes_explicit_artifact_policy_table() {
    let geometry_hot = RelationalDiagnosticsProfile::geometry_operational_hot_path();
    let geometry_rich = RelationalDiagnosticsProfile::geometry_rich_certification();

    let hot_trace = geometry_hot.artifact_policy(
        DiagnosticsScope::Transaction,
        DiagnosticsArtifactKind::DetailedTrace,
    );
    assert_eq!(hot_trace.delivery_class, DiagnosticsDeliveryClass::CanDefer);
    assert!(!hot_trace.enabled);
    assert_eq!(hot_trace.max_entries, 0);

    let hot_summary = geometry_hot.artifact_policy(
        DiagnosticsScope::Transaction,
        DiagnosticsArtifactKind::MinimalSummary,
    );
    assert_eq!(
        hot_summary.delivery_class,
        DiagnosticsDeliveryClass::MustBeHot
    );
    assert!(hot_summary.enabled);
    assert_eq!(hot_summary.max_entries, 64);

    let rich_comparison = geometry_rich.artifact_policy(
        DiagnosticsScope::Replay,
        DiagnosticsArtifactKind::Comparison,
    );
    assert_eq!(
        rich_comparison.delivery_class,
        DiagnosticsDeliveryClass::ReconstructableFromReplay
    );
    assert!(rich_comparison.enabled);
    assert_eq!(rich_comparison.max_entries, 768);

    let rich_hot_trace = geometry_rich.artifact_policy(
        DiagnosticsScope::Transaction,
        DiagnosticsArtifactKind::DetailedTrace,
    );
    assert_eq!(
        rich_hot_trace.delivery_class,
        DiagnosticsDeliveryClass::CanDefer
    );
    assert!(!rich_hot_trace.enabled);
    assert_eq!(rich_hot_trace.max_entries, 0);
}

#[test]
fn filter_artifact_canonicalizes_nested_field_order() {
    let profile = RelationalDiagnosticsProfile::default();
    let artifact = RelationalDiagnosticArtifact::new(
        DiagnosticsScope::History,
        DiagnosticsArtifactKind::MinimalSummary,
        DeterminismExpectation::Required,
        vec![RelationalDiagnosticsEntry {
            code: DiagnosticCode::CommitPublished,
            message: "ordered".to_string(),
            fields: RelationalDiagnosticFields::from_diagnostic_value(
                RelationalDiagnosticValue::object([
                    (
                        "b",
                        RelationalDiagnosticValue::object([
                            ("z", RelationalDiagnosticValue::Unsigned(2)),
                            ("a", RelationalDiagnosticValue::Unsigned(1)),
                        ]),
                    ),
                    ("a", RelationalDiagnosticValue::Unsigned(1)),
                ]),
            ),
        }],
    );

    let filtered = profile
        .filter_artifact(artifact)
        .expect("artifact should remain enabled");

    let expected =
        RelationalDiagnosticFields::from_diagnostic_value(RelationalDiagnosticValue::object([
            ("a", RelationalDiagnosticValue::Unsigned(1)),
            (
                "b",
                RelationalDiagnosticValue::object([
                    ("a", RelationalDiagnosticValue::Unsigned(1)),
                    ("z", RelationalDiagnosticValue::Unsigned(2)),
                ]),
            ),
        ]));
    assert_eq!(filtered.entries[0].fields, expected);
}
