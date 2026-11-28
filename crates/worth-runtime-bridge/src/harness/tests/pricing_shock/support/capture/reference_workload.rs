use super::*;
use crate::facade::{
    BridgeSubscriptionReferenceWorkloadCoverageProof,
    BridgeSubscriptionReferenceWorkloadDeclaration,
    BridgeSubscriptionReferenceWorkloadLaneArtifactSet,
    BridgeSubscriptionReferenceWorkloadManifestDraft, BridgeSubscriptionReferenceWorkloadReport,
};

pub(in crate::harness::tests::pricing_shock) fn pricing_reference_workload_lane_ids(
) -> BridgeSubscriptionReferenceWorkloadLaneIdSet {
    BridgeSubscriptionReferenceWorkloadLaneIdSet::from_declared_lane_labels([
        "authoritative-live",
        "time-only-routing",
        "historical-replay",
        "historical-basis-replay",
        "branch-local",
        "shared-fanout",
        "divergent-sharing-rejection",
        "stale-checkpoint-rejection",
        "restart-resume",
        "continuation",
        "denied-continuation",
        "preview-discard",
        "preview-promotion",
        "hostile-adapter-variation",
        "diagnostics-tier-variation",
        "canonical-ordering-hostility",
        "strategy-lowering-provenance",
        "bundle-insufficiency",
    ])
}

pub(in crate::harness::tests::pricing_shock) fn pricing_reference_workload_lane_requests(
) -> Vec<BridgeSubscriptionReferenceWorkloadLaneRequest> {
    vec![
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::HostileAdapterVariation,
            BridgeSubscriptionReferenceWorkloadFamilyKind::CollectionMembership,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::TimeOnlyRouting,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::HistoricalReplay,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::HistoricalBasisReplay,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::BranchLocal,
            BridgeSubscriptionReferenceWorkloadFamilyKind::CollectionMembership,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::SharedFanout,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::DivergentSharingRejection,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::StaleCheckpointRejection,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::RestartResume,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::Continuation,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::DeniedContinuation,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::PreviewDiscard,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::PreviewPromotion,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::AuthoritativeLive,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::DiagnosticsTierVariation,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::CanonicalOrderingHostility,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::StrategyLoweringProvenance,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
        BridgeSubscriptionReferenceWorkloadLaneRequest::new(
            BridgeSubscriptionReferenceWorkloadLaneKind::BundleInsufficiency,
            BridgeSubscriptionReferenceWorkloadFamilyKind::DetailExact,
        ),
    ]
}

pub(in crate::harness::tests::pricing_shock) fn pricing_reference_workload_manifest(
) -> BridgeSubscriptionReferenceWorkloadManifestSealed {
    BridgeSubscriptionReferenceWorkloadManifestDraft::new(
        BridgeSubscriptionReferenceWorkloadProductIdSet::from_declared_product_labels(
            (0..128).map(|slot| format!("product-{slot:03}")),
        ),
        BridgeSubscriptionReferenceWorkloadComponentIdSet::from_declared_component_labels([
            "steel", "rubber", "copper", "glass", "labor",
        ]),
        pricing_reference_workload_lane_ids(),
    )
    .seal()
    .expect("pricing reference workload manifest should seal")
}

pub(in crate::harness::tests::pricing_shock) fn capture_pricing_reference_workload_sufficiency(
    policy: BridgeRuntimePolicy,
    resource_request: worth_execution::ExecutionRequest<'_, '_>,
) -> BridgeSubscriptionReferenceWorkloadSufficiency {
    let scenario = generated_pricing_scenario();
    let truth = RelationalPricing::reference(resource_request, &scenario, None);
    let fixture_bundle = capture_pricing_workload_certification_bundle_at_truth(
        policy,
        &truth,
        BridgePreviewSessionIdentity::admit_bridge_owned("pricing:preview-reference-workload-skin"),
        resource_request,
    );
    let manifest = pricing_reference_workload_manifest();
    let declaration = BridgeSubscriptionReferenceWorkloadDeclaration::plan(
        &manifest,
        pricing_reference_workload_lane_requests(),
    )
    .expect("pricing reference workload should admit a declared lane plan");
    let lane_artifact_set =
        BridgeSubscriptionReferenceWorkloadLaneArtifactSet::admit(&manifest, &declaration)
            .expect("pricing reference workload should admit lane artifacts");
    let coverage_proof =
        BridgeSubscriptionReferenceWorkloadCoverageProof::prove(lane_artifact_set.clone())
            .expect("pricing reference workload should prove phase 17 coverage");
    BridgeSubscriptionReferenceWorkloadReport::seal(
        &manifest,
        &declaration,
        lane_artifact_set,
        &coverage_proof,
        &fixture_bundle.digest(),
    )
}
