use super::admitted_capability::AdmittedBasisCapability;
use super::lanes::{
    BasisOperationLane, CertificationLaneWitness, EffectAuthoringLaneWitness,
    InspectionLaneWitness, MaterializationLaneWitness, MutationPreparationLaneWitness,
    ObservationLaneWitness, PreviewCloseoutLaneWitness, ReplayLaneWitness,
    SubscriptionActivationLaneWitness, SubscriptionDeclarationLaneWitness,
};
use super::proofs::{
    AdvisoryBasisEligibility, BasisEligibility, DeferredBasisEligibility, DeniedBasisCapability,
    NormalizedBasisIntent,
};
use super::taxonomy::{
    BasisFamily, BasisLifecyclePosture, BasisVisibilityPosture, DeniedBasisCapabilityKind,
};

pub fn evaluate_basis_observation_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<BasisEligibility<ObservationLaneWitness>, DeniedBasisCapability> {
    evaluate_eligibility(normalized, ObservationLaneWitness::new())
}

pub fn evaluate_basis_mutation_preparation_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<BasisEligibility<MutationPreparationLaneWitness>, DeniedBasisCapability> {
    evaluate_eligibility(normalized, MutationPreparationLaneWitness::new())
}

pub fn evaluate_basis_replay_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<BasisEligibility<ReplayLaneWitness>, DeniedBasisCapability> {
    evaluate_eligibility(normalized, ReplayLaneWitness::new())
}

pub fn evaluate_basis_inspection_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<BasisEligibility<InspectionLaneWitness>, DeniedBasisCapability> {
    evaluate_eligibility(normalized, InspectionLaneWitness::new())
}

pub fn evaluate_basis_inspection_advisory_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<AdvisoryBasisEligibility<InspectionLaneWitness>, DeniedBasisCapability> {
    evaluate_basis_advisory_eligibility(normalized, InspectionLaneWitness::new())
}

pub fn evaluate_basis_materialization_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<BasisEligibility<MaterializationLaneWitness>, DeniedBasisCapability> {
    evaluate_eligibility(normalized, MaterializationLaneWitness::new())
}

pub fn evaluate_basis_subscription_declaration_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<BasisEligibility<SubscriptionDeclarationLaneWitness>, DeniedBasisCapability> {
    evaluate_eligibility(normalized, SubscriptionDeclarationLaneWitness::new())
}

pub fn evaluate_basis_subscription_activation_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<BasisEligibility<SubscriptionActivationLaneWitness>, DeniedBasisCapability> {
    evaluate_eligibility(normalized, SubscriptionActivationLaneWitness::new())
}

pub fn evaluate_basis_preview_closeout_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<BasisEligibility<PreviewCloseoutLaneWitness>, DeniedBasisCapability> {
    evaluate_eligibility(normalized, PreviewCloseoutLaneWitness::new())
}

pub fn evaluate_basis_certification_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<BasisEligibility<CertificationLaneWitness>, DeniedBasisCapability> {
    evaluate_eligibility(normalized, CertificationLaneWitness::new())
}

pub fn evaluate_basis_effect_authoring_deferred_eligibility(
    normalized: NormalizedBasisIntent,
) -> Result<DeferredBasisEligibility<EffectAuthoringLaneWitness>, DeniedBasisCapability> {
    evaluate_basis_deferred_eligibility(normalized, EffectAuthoringLaneWitness::new())
}

fn evaluate_basis_advisory_eligibility<L: BasisOperationLane>(
    normalized: NormalizedBasisIntent,
    lane: L,
) -> Result<AdvisoryBasisEligibility<L>, DeniedBasisCapability> {
    evaluate_denials(&normalized, L::lane_name())?;
    Ok(AdvisoryBasisEligibility::new(normalized, lane))
}

fn evaluate_basis_deferred_eligibility<L: BasisOperationLane>(
    normalized: NormalizedBasisIntent,
    lane: L,
) -> Result<DeferredBasisEligibility<L>, DeniedBasisCapability> {
    evaluate_denials(&normalized, L::lane_name())?;
    match support_posture_for(normalized.family(), L::lane_name()) {
        BasisSupportPosture::Deferred => Ok(DeferredBasisEligibility::new(
            normalized.clone(),
            lane,
            deferred_denial_kind(&normalized),
        )),
        _ => Err(DeniedBasisCapability::new(
            DeniedBasisCapabilityKind::OperationIneligible,
            "basis family is not eligible for the requested operation lane",
        )),
    }
}

fn evaluate_eligibility<L: BasisOperationLane>(
    normalized: NormalizedBasisIntent,
    lane: L,
) -> Result<BasisEligibility<L>, DeniedBasisCapability> {
    evaluate_denials(&normalized, L::lane_name())?;
    match support_posture_for(normalized.family(), L::lane_name()) {
        BasisSupportPosture::Admitted => Ok(BasisEligibility::new(normalized, lane)),
        BasisSupportPosture::Advisory => Err(DeniedBasisCapability::new(
            DeniedBasisCapabilityKind::OperationIneligible,
            "advisory basis cannot be silently promoted to admitted capability",
        )),
        BasisSupportPosture::Deferred => Err(deferred_denial(&normalized)),
        BasisSupportPosture::Unsupported => Err(DeniedBasisCapability::new(
            DeniedBasisCapabilityKind::OperationIneligible,
            "basis family is not eligible for the requested operation lane",
        )),
    }
}

fn evaluate_denials(
    normalized: &NormalizedBasisIntent,
    operation_lane: &'static str,
) -> Result<(), DeniedBasisCapability> {
    if let Some(kind) = policy_or_scope_denial_kind(normalized) {
        return Err(DeniedBasisCapability::new(
            kind,
            "policy or tenant/schema posture denies the requested basis lane",
        ));
    }

    if preview_basis_has_drifted(normalized) {
        return Err(DeniedBasisCapability::new(
            DeniedBasisCapabilityKind::PreviewDrifted,
            "stale preview basis denies before operation artifacts exist",
        ));
    }

    if historical_replay_lacks_retained_support(normalized, operation_lane) {
        return Err(DeniedBasisCapability::new(
            DeniedBasisCapabilityKind::HistoricalReplayUnsupported,
            "historical replay is unsupported for this retained basis",
        ));
    }

    if lower_runtime_binding_is_missing(normalized) {
        return Err(DeniedBasisCapability::new(
            DeniedBasisCapabilityKind::LowerRuntimeBindingMissing,
            "lower-runtime basis binding is required before eligibility can admit",
        ));
    }

    Ok(())
}

fn policy_or_scope_denial_kind(
    normalized: &NormalizedBasisIntent,
) -> Option<DeniedBasisCapabilityKind> {
    (normalized.visibility() == BasisVisibilityPosture::PolicyMasked).then(|| {
        normalized
            .eligibility_denial_cause()
            .map(|cause| cause.denied_capability_kind())
            .unwrap_or(DeniedBasisCapabilityKind::PolicyMasked)
    })
}

fn preview_basis_has_drifted(normalized: &NormalizedBasisIntent) -> bool {
    normalized.lifecycle() == BasisLifecyclePosture::PreviewStale
}

fn historical_replay_lacks_retained_support(
    normalized: &NormalizedBasisIntent,
    operation_lane: &'static str,
) -> bool {
    operation_lane == "replay"
        && matches!(
            normalized.family(),
            BasisFamily::HistoricalSnapshot | BasisFamily::HistoricalCommit
        )
        && normalized.visibility() == BasisVisibilityPosture::Advisory
}

fn lower_runtime_binding_is_missing(normalized: &NormalizedBasisIntent) -> bool {
    normalized
        .lower_runtime_binding_digest()
        .is_some_and(|digest| digest.starts_with("missing-runtime-snapshot:"))
}

fn deferred_denial(normalized: &NormalizedBasisIntent) -> DeniedBasisCapability {
    let kind = deferred_denial_kind(normalized);
    DeniedBasisCapability::new(
        kind,
        "future-neighbor basis support is deferred and leaves zero operational residue",
    )
}

fn deferred_denial_kind(normalized: &NormalizedBasisIntent) -> DeniedBasisCapabilityKind {
    match normalized.family() {
        BasisFamily::DurableReload => DeniedBasisCapabilityKind::DurableOverclaim,
        BasisFamily::StoreBacked => DeniedBasisCapabilityKind::StoreBackedDeferred,
        _ => DeniedBasisCapabilityKind::OperationIneligible,
    }
}

pub fn admit_basis_capability<L: BasisOperationLane>(
    eligibility: BasisEligibility<L>,
) -> AdmittedBasisCapability<L> {
    AdmittedBasisCapability::new(eligibility)
}

#[derive(Clone, Copy)]
enum BasisSupportPosture {
    Admitted,
    Advisory,
    Deferred,
    Unsupported,
}

const SUPPORT: &[(BasisFamily, &str, BasisSupportPosture)] = &{
    use BasisFamily::*;
    use BasisSupportPosture::*;

    [
        (CurrentHead, "observation", Admitted),
        (CurrentHead, "mutation_preparation", Admitted),
        (CurrentHead, "inspection", Admitted),
        (CurrentHead, "materialization", Admitted),
        (CurrentHead, "subscription_declaration", Admitted),
        (CurrentHead, "subscription_activation", Admitted),
        (CurrentHead, "certification", Admitted),
        (BranchHead, "observation", Admitted),
        (BranchHead, "mutation_preparation", Admitted),
        (BranchHead, "inspection", Admitted),
        (BranchHead, "subscription_declaration", Admitted),
        (BranchHead, "subscription_activation", Admitted),
        (BranchSnapshot, "observation", Admitted),
        (BranchSnapshot, "mutation_preparation", Admitted),
        (BranchSnapshot, "inspection", Admitted),
        (Preview, "preview_closeout", Admitted),
        (Preview, "inspection", Admitted),
        (Preview, "subscription_declaration", Admitted),
        (Preview, "subscription_activation", Admitted),
        (PreviewDerived, "inspection", Advisory),
        (PreviewDerived, "observation", Admitted),
        (RuntimeSnapshot, "observation", Admitted),
        (RuntimeSnapshot, "inspection", Admitted),
        (RuntimeSnapshot, "subscription_declaration", Admitted),
        (RuntimeSnapshot, "subscription_activation", Admitted),
        (HistoricalSnapshot, "observation", Admitted),
        (HistoricalSnapshot, "replay", Admitted),
        (HistoricalSnapshot, "inspection", Admitted),
        (HistoricalSnapshot, "materialization", Admitted),
        (HistoricalSnapshot, "subscription_declaration", Admitted),
        (HistoricalSnapshot, "subscription_activation", Admitted),
        (HistoricalCommit, "observation", Admitted),
        (HistoricalCommit, "replay", Admitted),
        (HistoricalCommit, "inspection", Admitted),
        (HistoricalCommit, "materialization", Admitted),
        (HistoricalCommit, "subscription_declaration", Admitted),
        (HistoricalCommit, "subscription_activation", Admitted),
        (TenantScoped, "observation", Admitted),
        (TenantScoped, "mutation_preparation", Admitted),
        (TenantScoped, "inspection", Admitted),
        (TenantScoped, "subscription_declaration", Admitted),
        (TenantScoped, "subscription_activation", Admitted),
        (PolicyScoped, "observation", Admitted),
        (PolicyScoped, "mutation_preparation", Admitted),
        (PolicyScoped, "inspection", Admitted),
        (PolicyScoped, "subscription_declaration", Admitted),
        (PolicyScoped, "subscription_activation", Admitted),
        (StoreBacked, "effect_authoring", Deferred),
        (StoreBacked, "observation", Deferred),
        (StoreBacked, "replay", Deferred),
        (DurableReload, "effect_authoring", Deferred),
        (DurableReload, "certification", Deferred),
    ]
};

fn support_posture_for(family: BasisFamily, lane: &str) -> BasisSupportPosture {
    SUPPORT
        .iter()
        .find_map(|&(row_family, row_lane, posture)| {
            (row_family == family && row_lane == lane).then_some(posture)
        })
        .unwrap_or(BasisSupportPosture::Unsupported)
}
