mod comparison_reports;
mod manifest_cost_and_schema;
mod precedence_ordering_and_bundle;
mod temporal_async_bundle;

use crate::facade::{
    BridgeSubscriptionCertificationAssemblyPlan, BridgeSubscriptionCertificationBundleDraft,
    BridgeSubscriptionCertificationCostProfile, BridgeSubscriptionCertificationScratch,
    BridgeSubscriptionReferenceWorkloadComponentIdSet,
    BridgeSubscriptionReferenceWorkloadLaneIdSet, BridgeSubscriptionReferenceWorkloadManifestDraft,
    BridgeSubscriptionReferenceWorkloadProductIdSet, BridgeSubscriptionSourceArtifactIndex,
};

fn product_ids() -> BridgeSubscriptionReferenceWorkloadProductIdSet {
    BridgeSubscriptionReferenceWorkloadProductIdSet::from_declared_product_labels(
        (0..128).map(|slot| format!("product-{slot:03}")),
    )
}

fn component_ids() -> BridgeSubscriptionReferenceWorkloadComponentIdSet {
    BridgeSubscriptionReferenceWorkloadComponentIdSet::from_declared_component_labels([
        "steel", "rubber", "copper", "glass", "labor",
    ])
}

fn lane_ids() -> BridgeSubscriptionReferenceWorkloadLaneIdSet {
    BridgeSubscriptionReferenceWorkloadLaneIdSet::from_declared_lane_labels([
        "authoritative-live",
        "historical-replay",
        "branch-local",
        "preview-discard",
    ])
}

fn sealed_certification_bundle(
    source_inputs: Vec<crate::facade::BridgeSubscriptionSourceArtifactInput>,
    rich_diagnostics_admitted: bool,
) -> crate::facade::BridgeSubscriptionCertificationBundleSealed {
    let manifest = BridgeSubscriptionReferenceWorkloadManifestDraft::new(
        product_ids(),
        component_ids(),
        lane_ids(),
    )
    .seal()
    .expect("manifest should seal");
    let index = BridgeSubscriptionSourceArtifactIndex::build(source_inputs);
    let plan = BridgeSubscriptionCertificationAssemblyPlan::plan(&manifest, &index);
    let cost_profile = BridgeSubscriptionCertificationCostProfile::admit(
        crate::facade::BridgeSubscriptionCertificationDensityPosture::SparseCertificationWindow,
        16,
        16,
        32,
        rich_diagnostics_admitted,
    )
    .expect("sparse certification profile should admit");
    let scratch = BridgeSubscriptionCertificationScratch::prepare(&cost_profile);
    let draft = BridgeSubscriptionCertificationBundleDraft::assemble(plan, cost_profile, scratch)
        .expect("admitted certification bundle should assemble");
    draft.seal()
}

fn active_source_inputs(
    declaration_role: crate::facade::BridgeSubscriptionSourceArtifactRole,
    strategy_role: crate::facade::BridgeSubscriptionSourceArtifactRole,
) -> Vec<crate::facade::BridgeSubscriptionSourceArtifactInput> {
    vec![
        source_artifact(
            crate::facade::BridgeSubscriptionSourceArtifactKind::Declaration,
            declaration_role,
        ),
        source_artifact(
            crate::facade::BridgeSubscriptionSourceArtifactKind::AdmittedSubscription,
            crate::facade::BridgeSubscriptionSourceArtifactRole::Stable,
        ),
        source_artifact(
            crate::facade::BridgeSubscriptionSourceArtifactKind::ActiveDelivery,
            crate::facade::BridgeSubscriptionSourceArtifactRole::Stable,
        ),
        source_artifact(
            crate::facade::BridgeSubscriptionSourceArtifactKind::StrategyLowering,
            strategy_role,
        ),
    ]
}

fn source_artifact(
    artifact_kind: crate::facade::BridgeSubscriptionSourceArtifactKind,
    role: crate::facade::BridgeSubscriptionSourceArtifactRole,
) -> crate::facade::BridgeSubscriptionSourceArtifactInput {
    crate::facade::BridgeSubscriptionSourceArtifactInput::from_evidence(
        crate::facade::BridgeSubscriptionSourceArtifactEvidence::scenario(
            artifact_kind,
            crate::facade::BridgeSubscriptionSourceArtifactScenario::CertificationBundle,
            role,
        ),
    )
}
