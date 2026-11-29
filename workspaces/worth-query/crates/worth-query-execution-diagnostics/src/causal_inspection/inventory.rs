use worth_runtime_bridge::facade::BridgeCausalEvidenceFamily as BridgeFamily;
pub use worth_runtime_bridge::facade::BridgeCausalEvidenceOwner as CausalEvidenceOwner;

// Query evidence identities use this order and these labels. Families with a
// native Bridge spelling take that label from its owner.
macro_rules! query_evidence_families {
    ($($family:ident => ($bridge:expr, $label:expr, $surface:literal, $identity:literal)),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
        pub enum CausalEvidenceFamily { $($family),+ }

        impl CausalEvidenceFamily {
            pub const ALL: [Self; 20] = [$(Self::$family),+];

            pub fn as_str(&self) -> &'static str {
                match self { $(Self::$family => $label),+ }
            }

            pub(super) fn bridge_family(self) -> Option<BridgeFamily> {
                match self { $(Self::$family => $bridge),+ }
            }

            fn inventory_row(self) -> CausalEvidenceInventoryRow {
                let (surface, identity) = match self { $(Self::$family => ($surface, $identity)),+ };
                CausalEvidenceInventoryRow::new(self.owner(), self, surface, identity)
            }
        }
    };
}

query_evidence_families! {
    QueryInspection => (None, "query_inspection", "WorthQueryInspection", "inspection_digest"),
    QueryMutationCausality => (None, "query_mutation_causality", "WorthQueryMutationCausalityEvidence", "causality_digest"),
    QueryMutationProvenance => (None, "query_mutation_provenance", "WorthQueryMutationProvenanceEvidence", "feedback_provenance_digest"),
    RelationalAuthority => (Some(BridgeFamily::RelationalAuthority), BridgeFamily::RelationalAuthority.as_str(), "commit/snapshot/branch authority identity", "relational_authority_digest"),
    RelationalDecision => (Some(BridgeFamily::RelationalAuthority), "relational_decision", "relational decision evidence", "relational_decision_digest"),
    BridgeRoute => (Some(BridgeFamily::BridgeRoute), BridgeFamily::BridgeRoute.as_str(), "BridgeDiagnosticsFacade::route_records", "route_digest"),
    BridgeEvaluation => (Some(BridgeFamily::BridgeHistoricalEvaluation), "bridge_evaluation", "BridgeDiagnosticsFacade::historical_evaluation_records", "evaluation_digest"),
    BridgeSourceMaterialization => (Some(BridgeFamily::BridgeSourceMaterialization), BridgeFamily::BridgeSourceMaterialization.as_str(), "BridgeDiagnosticsFacade::source_materialization_records", "source_materialization_digest"),
    BridgeSourceFailure => (Some(BridgeFamily::BridgeSourceFailure), BridgeFamily::BridgeSourceFailure.as_str(), "BridgeDiagnosticsFacade::source_failure_records", "source_failure_digest"),
    BridgeContinuity => (Some(BridgeFamily::BridgeContinuity), BridgeFamily::BridgeContinuity.as_str(), "BridgeDiagnosticsFacade::continuity_records", "continuity_digest"),
    SignalInvalidation => (Some(BridgeFamily::SignalInvalidation), BridgeFamily::SignalInvalidation.as_str(), "signal invalidation evidence", "signal_invalidation_digest"),
    SignalEvaluation => (Some(BridgeFamily::SignalEvaluation), BridgeFamily::SignalEvaluation.as_str(), "signal evaluation evidence", "signal_evaluation_digest"),
    SignalForensicAvailability => (Some(BridgeFamily::SignalForensicAvailability), BridgeFamily::SignalForensicAvailability.as_str(), "diagnostics_for_graph(...).forensic()", "forensic_availability_digest"),
    SignalReplayCursor => (Some(BridgeFamily::SignalReplayCursor), BridgeFamily::SignalReplayCursor.as_str(), "signal replay cursor evidence", "signal_replay_cursor_digest"),
    SignalLineage => (Some(BridgeFamily::SignalLineage), BridgeFamily::SignalLineage.as_str(), "signal lineage artifact evidence", "signal_lineage_digest"),
    SignalProvenance => (Some(BridgeFamily::SignalProvenance), BridgeFamily::SignalProvenance.as_str(), "signal provenance artifact evidence", "signal_provenance_digest"),
    Lineage => (Some(BridgeFamily::SignalLineage), "lineage", "lineage artifact identity", "lineage_digest"),
    Provenance => (None, "provenance", "provenance artifact identity", "provenance_digest"),
    Policy => (None, "policy", "query policy evidence", "policy_digest"),
    Redaction => (None, "redaction", "query redaction posture evidence", "redaction_digest"),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CausalEvidenceInventoryRow {
    owner: CausalEvidenceOwner,
    family: CausalEvidenceFamily,
    authority_surface: &'static str,
    query_reference_identity: &'static str,
}

impl CausalEvidenceInventoryRow {
    const fn new(
        owner: CausalEvidenceOwner,
        family: CausalEvidenceFamily,
        authority_surface: &'static str,
        query_reference_identity: &'static str,
    ) -> Self {
        Self {
            owner,
            family,
            authority_surface,
            query_reference_identity,
        }
    }

    pub fn owner(&self) -> CausalEvidenceOwner {
        self.owner
    }

    pub fn family(&self) -> CausalEvidenceFamily {
        self.family
    }

    pub fn authority_surface(&self) -> &'static str {
        self.authority_surface
    }

    pub fn query_reference_identity(&self) -> &'static str {
        self.query_reference_identity
    }
}

impl CausalEvidenceFamily {
    pub(super) fn owner(self) -> CausalEvidenceOwner {
        self.bridge_family()
            .map_or(CausalEvidenceOwner::Query, |family| family.expected_owner())
    }
}

pub fn causal_evidence_inventory_rows() -> Vec<CausalEvidenceInventoryRow> {
    CausalEvidenceFamily::ALL
        .into_iter()
        .map(CausalEvidenceFamily::inventory_row)
        .collect()
}
