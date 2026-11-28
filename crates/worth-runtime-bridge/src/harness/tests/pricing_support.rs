use crate::diagnostics::BridgeHistoricalEvaluationRecordIdentity;
use crate::error::BridgeDeliveryErrorKind;
use crate::facade::{
    BridgeAspectRegistrationId, BridgeFailureClass, BridgeReplayErrorKind, BridgeRouteErrorKind,
    BridgeSignalBranchIdentity, BridgeWritebackFamilyKind, BridgeWritebackOutcomeClass,
    BridgeWritebackStrategyClass, FineGrainedMatchStatus, SubscriptionSliceKind,
    TruthBranchIdentity, TruthCommitIdentity, TruthDeltaSurfaceKind, TruthSnapshotIdentity,
};
use crate::identity::BridgeIdentity;
use crate::preview::BridgePreviewSessionIdentity;
use crate::routing::{BridgeInvalidationIdentity, BridgeRouteIdentity};
use crate::snapshot::BridgeTruthViewSelectorIdentity;
use sha2::{Digest, Sha256};
use std::fmt;

mod simulation_evidence;

pub(super) use simulation_evidence::{
    PricingShockRankedMaterialDamageSet, PricingShockSimulationIterationTrace,
    PricingShockSimulationMaterialSummary, PricingShockSimulationSuite,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingReferenceBundle {
    pub(super) source_branch: TruthBranchIdentity,
    pub(super) source_commit: TruthCommitIdentity,
    pub(super) route_snapshot: TruthSnapshotIdentity,
    pub(super) delivered_target_count: usize,
    pub(super) route_entry_count: usize,
    pub(super) evaluation_record_identity: BridgeHistoricalEvaluationRecordIdentity,
    pub(super) evaluation_selector_identity: BridgeTruthViewSelectorIdentity,
    pub(super) main_snapshot: TruthSnapshotIdentity,
    pub(super) main_rubber_cost_cents: i64,
    pub(super) speculative_truth_branch: TruthBranchIdentity,
    pub(super) speculative_signal_branch: BridgeSignalBranchIdentity,
    pub(super) speculative_commit: TruthCommitIdentity,
    pub(super) speculative_snapshot: TruthSnapshotIdentity,
    pub(super) speculative_rubber_cost_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingAspectBundle {
    pub(super) route_identity: BridgeRouteIdentity,
    pub(super) snapshot: TruthSnapshotIdentity,
    pub(super) source_branch: TruthBranchIdentity,
    pub(super) source_commit: TruthCommitIdentity,
    pub(super) truth_surface_kind: TruthDeltaSurfaceKind,
    pub(super) fine_grained_match_status: FineGrainedMatchStatus,
    pub(super) aspect_registration_id: BridgeAspectRegistrationId,
    pub(super) subscription_slice_kind: SubscriptionSliceKind,
    pub(super) target_canonical_basis: String,
    pub(super) invalidation_target: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingFailureBundle {
    pub(super) error_kind: BridgeDeliveryErrorKind,
    pub(super) failure_class: BridgeFailureClass,
    pub(super) source_commit: TruthCommitIdentity,
    pub(super) source_snapshot: TruthSnapshotIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingReplayBundle {
    pub(super) source_commit: TruthCommitIdentity,
    pub(super) source_snapshot: TruthSnapshotIdentity,
    pub(super) route_identity: BridgeRouteIdentity,
    pub(super) invalidation_identity: BridgeInvalidationIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingCertificationMatrix {
    pub(super) reference: PricingReferenceBundle,
    pub(super) replay: PricingReplayBundle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingDiscardBundle {
    pub(super) live_main_snapshot: String,
    pub(super) speculative_rubber_cost_cents: i64,
    pub(super) post_discard_main_snapshot: String,
    pub(super) post_discard_main_steel_cost_cents: i64,
    pub(super) session_closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingPromotionBundle {
    pub(super) main_snapshot: String,
    pub(super) speculative_snapshot: String,
    pub(super) main_rubber_cost_cents: i64,
    pub(super) speculative_rubber_cost_cents: i64,
    pub(super) promotion_session_identity: BridgePreviewSessionIdentity,
    pub(super) session_closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingFanoutBundle {
    pub(super) total_deliveries: usize,
    pub(super) first_delivery_target_count: usize,
    pub(super) second_delivery_target_count: usize,
    pub(super) second_source_commit: TruthCommitIdentity,
    pub(super) second_snapshot: String,
    pub(super) branch_snapshot: String,
    pub(super) branch_steel_cost_cents: i64,
    pub(super) retained_target_count: usize,
    pub(super) first_target: String,
    pub(super) last_target: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingRestartReplayBundle {
    pub(super) source_commit: TruthCommitIdentity,
    pub(super) source_snapshot: TruthSnapshotIdentity,
    pub(super) route_identity: BridgeRouteIdentity,
    pub(super) invalidation_identity: BridgeInvalidationIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingRestartFailureBundle {
    pub(super) error_kind: BridgeReplayErrorKind,
    pub(super) replay_mismatch_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingWritebackBundle {
    pub(super) family_kind: BridgeWritebackFamilyKind,
    pub(super) strategy_class: BridgeWritebackStrategyClass,
    pub(super) commit_outcome_class: BridgeWritebackOutcomeClass,
    pub(super) noop_outcome_class: BridgeWritebackOutcomeClass,
    pub(super) committed_effect_intent_digest: String,
    pub(super) retried_effect_intent_digest: String,
    pub(super) shared_authoritative_artifact: bool,
    pub(super) authority_commit_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingHistoricalProvenanceBundle {
    pub(super) main_commit: TruthCommitIdentity,
    pub(super) main_snapshot: TruthSnapshotIdentity,
    pub(super) main_regime: String,
    pub(super) main_external_factor_microunits: i64,
    pub(super) shock_commit: TruthCommitIdentity,
    pub(super) shock_snapshot: TruthSnapshotIdentity,
    pub(super) shock_regime: String,
    pub(super) shock_external_factor_microunits: i64,
    pub(super) shock_factor_delta_microunits: i64,
    pub(super) shock_trend_delta_microunits: i64,
    pub(super) shock_jump_delta_microunits: i64,
    pub(super) shock_delta_microunits: i64,
    pub(super) shock_multiplier_per_mille: i64,
    pub(super) representative_sku: String,
    pub(super) representative_retail_price_cents: i64,
    pub(super) representative_shipping_cost_cents: i64,
    pub(super) representative_fuel_shipping_component_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingPortfolioBlastRadiusBundle {
    pub(super) product_count: usize,
    pub(super) main_repricing_count: usize,
    pub(super) shock_repricing_count: usize,
    pub(super) main_margin_floor_breach_count: usize,
    pub(super) shock_margin_floor_breach_count: usize,
    pub(super) positive_retail_delta_count: usize,
    pub(super) total_retail_delta_cents: i64,
    pub(super) max_retail_delta_sku: String,
    pub(super) max_retail_delta_cents: i64,
    pub(super) top_margin_erosion_family: String,
    pub(super) top_margin_erosion_cents: i64,
    pub(super) most_shipping_sensitive_family: String,
    pub(super) most_shipping_sensitive_delta_cents: i64,
    pub(super) most_material_sensitive_family: String,
    pub(super) most_material_sensitive_delta_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingCrisisBundle {
    pub(super) crisis_name: String,
    pub(super) affected_product_count: usize,
    pub(super) main_total_retail_cents: i64,
    pub(super) crisis_total_retail_cents: i64,
    pub(super) total_retail_delta_cents: i64,
    pub(super) top_impacted_family: String,
    pub(super) top_impacted_family_delta_cents: i64,
    pub(super) dominant_shock_material: String,
    pub(super) dominant_shock_multiplier_per_mille: i64,
    pub(super) policy_pressure_family: String,
    pub(super) policy_pressure_bps: i64,
    pub(super) top_exposure_material: String,
    pub(super) top_exposure_material_delta_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PricingStrategyBundle {
    pub(super) hold_unprofitable_count: usize,
    pub(super) partial_absorb_unprofitable_count: usize,
    pub(super) targeted_reprice_positive_delta_count: usize,
    pub(super) targeted_reprice_total_delta_cents: i64,
    pub(super) hold_total_margin_delta_cents: i64,
    pub(super) partial_absorb_total_margin_delta_cents: i64,
    pub(super) targeted_reprice_margin_recovery_cents: i64,
    pub(super) recommended_strategy: String,
    pub(super) recommendation_reason: String,
    pub(super) promotion_strategy: String,
}
