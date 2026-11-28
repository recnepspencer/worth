use super::*;
use crate::facade::{
    BridgeSubscriptionReferenceWorkloadManifestDraft, BridgeSubscriptionReferenceWorkloadReport,
};

#[test]
fn bridge_harness_subscription_suite_36_reference_workload_requires_declared_lanes() {
    let manifest = BridgeSubscriptionReferenceWorkloadManifestDraft::new(
        product_ids(),
        component_ids(),
        BridgeSubscriptionReferenceWorkloadLaneIdSet::from_declared_lane_labels([
            "authoritative-live",
        ]),
    )
    .seal()
    .expect("single-lane manifest should seal before workload admission");

    let insufficient = BridgeSubscriptionReferenceWorkloadReport::run(
        &manifest,
        vec![BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::AuthoritativeLive,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        )],
    )
    .expect_err("reference workload certification requires at least two lanes");
    assert_eq!(
        insufficient.rejection_kind(),
        BridgeSubscriptionReferenceWorkloadRejectionKind::InsufficientLaneSet
    );

    let duplicate_only = BridgeSubscriptionReferenceWorkloadReport::run(
        &manifest,
        vec![
            BridgeSubscriptionReferenceWorkloadLaneRequest::new(
                BridgeSubscriptionReferenceWorkloadLaneKind::AuthoritativeLive,
                BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
            ),
            BridgeSubscriptionReferenceWorkloadLaneRequest::new(
                BridgeSubscriptionReferenceWorkloadLaneKind::AuthoritativeLive,
                BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
            ),
        ],
    )
    .expect_err("duplicate lane requests must not satisfy cross-lane certification");
    assert_eq!(
        duplicate_only.rejection_kind(),
        BridgeSubscriptionReferenceWorkloadRejectionKind::InsufficientLaneSet
    );

    let undeclared = BridgeSubscriptionReferenceWorkloadReport::run(
        &manifest,
        vec![
            BridgeSubscriptionReferenceWorkloadLaneRequest::new(
                BridgeSubscriptionReferenceWorkloadLaneKind::AuthoritativeLive,
                BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
            ),
            BridgeSubscriptionReferenceWorkloadLaneRequest::new(
                BridgeSubscriptionReferenceWorkloadLaneKind::DiagnosticsTierVariation,
                BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
            ),
        ],
    )
    .expect_err("requested lanes must be present in the sealed manifest");
    assert_eq!(
        undeclared.rejection_kind(),
        BridgeSubscriptionReferenceWorkloadRejectionKind::LaneNotDeclaredByManifest
    );
    assert_eq!(
        undeclared.lane_kind(),
        Some(BridgeSubscriptionReferenceWorkloadLaneKind::DiagnosticsTierVariation)
    );

    let no_control_manifest = BridgeSubscriptionReferenceWorkloadManifestDraft::new(
        product_ids(),
        component_ids(),
        BridgeSubscriptionReferenceWorkloadLaneIdSet::from_declared_lane_labels([
            "diagnostics-tier-variation",
            "hostile-adapter-variation",
        ]),
    )
    .seal()
    .expect("non-control lanes can be declared, but cannot certify alone");
    let no_control = BridgeSubscriptionReferenceWorkloadReport::run(
        &no_control_manifest,
        vec![
            BridgeSubscriptionReferenceWorkloadLaneRequest::new(
                BridgeSubscriptionReferenceWorkloadLaneKind::DiagnosticsTierVariation,
                BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
            ),
            BridgeSubscriptionReferenceWorkloadLaneRequest::new(
                BridgeSubscriptionReferenceWorkloadLaneKind::HostileAdapterVariation,
                BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
            ),
        ],
    )
    .expect_err("reference workload certification requires authoritative control");
    assert_eq!(
        no_control.rejection_kind(),
        BridgeSubscriptionReferenceWorkloadRejectionKind::MissingAuthoritativeControlLane
    );
}
