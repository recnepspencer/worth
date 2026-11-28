use crate::facade::{
    BridgeSubscriptionCertificationBundleInsufficiencyReport,
    BridgeSubscriptionCertificationCostPostureReport,
    BridgeSubscriptionCertificationDeniedContinuationReport,
    BridgeSubscriptionCertificationFanoutReport,
    BridgeSubscriptionCertificationHistoricalBasisReport,
    BridgeSubscriptionCertificationMultiFailurePrecedenceReport,
    BridgeSubscriptionCertificationOrderingHostilityReport,
    BridgeSubscriptionCertificationSchemaParityReport,
    BridgeSubscriptionCertificationStaleCheckpointReport,
    BridgeSubscriptionCertificationStrategyLoweringReport,
    BridgeSubscriptionReferenceWorkloadComponentIdSet,
    BridgeSubscriptionReferenceWorkloadCoverageProof,
    BridgeSubscriptionReferenceWorkloadDeclaration, BridgeSubscriptionReferenceWorkloadFamilyKind,
    BridgeSubscriptionReferenceWorkloadLaneArtifactSet,
    BridgeSubscriptionReferenceWorkloadLaneIdSet, BridgeSubscriptionReferenceWorkloadLaneKind,
    BridgeSubscriptionReferenceWorkloadLaneRequest,
    BridgeSubscriptionReferenceWorkloadManifestDraft,
    BridgeSubscriptionReferenceWorkloadProductIdSet, BridgeSubscriptionReferenceWorkloadReport,
    BridgeSubscriptionTemporalAsyncCertificationCloseoutRequest,
};

use super::super::*;

pub(crate) fn temporal_async_closeout_request(
    resource_request: worth_execution::ExecutionRequest<'_, '_>,
) -> BridgeSubscriptionTemporalAsyncCertificationCloseoutRequest {
    temporal_async_closeout_request_with_seed("a", resource_request)
}

pub(crate) fn temporal_async_closeout_request_with_seed(
    seed: &str,
    resource_request: worth_execution::ExecutionRequest<'_, '_>,
) -> BridgeSubscriptionTemporalAsyncCertificationCloseoutRequest {
    let equivalent = temporal_async_bundle_equivalent_comparison(seed, resource_request);
    let diagnostics_delta =
        temporal_async_bundle_diagnostics_delta_comparison(seed, resource_request);
    let divergent = temporal_async_bundle_divergent_comparison(seed, resource_request);

    BridgeSubscriptionTemporalAsyncCertificationCloseoutRequest::new(
        BridgeSubscriptionCertificationCostPostureReport::certify(),
        BridgeSubscriptionCertificationSchemaParityReport::certify(),
        BridgeSubscriptionCertificationMultiFailurePrecedenceReport::certify(),
        BridgeSubscriptionCertificationOrderingHostilityReport::certify(),
        BridgeSubscriptionCertificationStaleCheckpointReport::certify(),
        BridgeSubscriptionCertificationBundleInsufficiencyReport::certify(),
        BridgeSubscriptionCertificationHistoricalBasisReport::certify(),
        BridgeSubscriptionCertificationStrategyLoweringReport::certify(),
        BridgeSubscriptionCertificationFanoutReport::certify(),
        BridgeSubscriptionCertificationDeniedContinuationReport::certify(),
        equivalent,
        diagnostics_delta,
        divergent,
        local_reference_workload_sufficiency(),
    )
}

pub(crate) fn divergent_closeout_request(
    resource_request: worth_execution::ExecutionRequest<'_, '_>,
) -> BridgeSubscriptionTemporalAsyncCertificationCloseoutRequest {
    let divergent = temporal_async_bundle_divergent_comparison("incomplete", resource_request);

    BridgeSubscriptionTemporalAsyncCertificationCloseoutRequest::new(
        BridgeSubscriptionCertificationCostPostureReport::certify(),
        BridgeSubscriptionCertificationSchemaParityReport::certify(),
        BridgeSubscriptionCertificationMultiFailurePrecedenceReport::certify(),
        BridgeSubscriptionCertificationOrderingHostilityReport::certify(),
        BridgeSubscriptionCertificationStaleCheckpointReport::certify(),
        BridgeSubscriptionCertificationBundleInsufficiencyReport::certify(),
        BridgeSubscriptionCertificationHistoricalBasisReport::certify(),
        BridgeSubscriptionCertificationStrategyLoweringReport::certify(),
        BridgeSubscriptionCertificationFanoutReport::certify(),
        BridgeSubscriptionCertificationDeniedContinuationReport::certify(),
        divergent.clone(),
        divergent.clone(),
        divergent,
        local_reference_workload_sufficiency(),
    )
}

fn local_reference_workload_sufficiency(
) -> crate::facade::BridgeSubscriptionReferenceWorkloadSufficiency {
    let manifest = BridgeSubscriptionReferenceWorkloadManifestDraft::new(
        BridgeSubscriptionReferenceWorkloadProductIdSet::from_declared_product_labels(
            (0..128).map(|slot| format!("product-{slot:03}")),
        ),
        BridgeSubscriptionReferenceWorkloadComponentIdSet::from_declared_component_labels([
            "steel", "rubber", "copper", "glass", "labor",
        ]),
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
        ]),
    )
    .seal()
    .expect("reference workload manifest should seal");
    let declaration = BridgeSubscriptionReferenceWorkloadDeclaration::plan(
        &manifest,
        reference_workload_lane_requests(),
    )
    .expect("reference workload declaration should admit");
    let lane_artifact_set =
        BridgeSubscriptionReferenceWorkloadLaneArtifactSet::admit(&manifest, &declaration)
            .expect("reference workload lane artifacts should admit");
    let coverage_proof =
        BridgeSubscriptionReferenceWorkloadCoverageProof::prove(lane_artifact_set.clone())
            .expect("reference workload coverage should prove");
    BridgeSubscriptionReferenceWorkloadReport::seal(
        &manifest,
        &declaration,
        lane_artifact_set,
        &coverage_proof,
        "phase18-fixture-evidence",
    )
}

fn reference_workload_lane_requests() -> Vec<BridgeSubscriptionReferenceWorkloadLaneRequest> {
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
