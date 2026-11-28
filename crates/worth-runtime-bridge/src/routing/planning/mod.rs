mod canonical;
mod ingestion;
mod plan;
mod summaries;

use crate::identity::{BridgeIdentity, BridgeIdentityEvidence, RouteIdentityTag};

pub type BridgeRouteIdentity = BridgeIdentity<RouteIdentityTag>;

impl BridgeRouteIdentity {
    pub fn from_bridge_evidence(evidence_identity: &BridgeIdentityEvidence) -> Self {
        Self::admit_bridge_owned(format!(
            "bridge-route:external-authority-evidence:{}",
            evidence_identity.as_str()
        ))
    }
}

pub use plan::BridgePlannedRoute;
pub use summaries::{
    BridgeExecutionCounts, BridgePlanningProvenance, BridgePlanningSummary,
    BridgeRouteSourceSummary, BridgeRoutingSummary,
};

pub(crate) use ingestion::IngestedBridgePatch;
pub(crate) use plan::{plan_ingested_patch, BridgePreparedDelivery};
