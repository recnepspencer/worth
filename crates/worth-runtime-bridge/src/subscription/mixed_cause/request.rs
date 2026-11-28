use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use crate::input::envelope::BridgeCommittedPatchEnvelope;
use crate::source::{
    AdmittedBridgeAsyncCompletion, BridgeAsyncClassifiedDeniedCompletion,
    BridgeAsyncDeniedCompletion, BridgeAsyncRetryLineage, BridgeAsyncRevalidationLineage,
};
use crate::subscription::{
    BridgeSubscriptionCounters, BridgeSubscriptionMixedCauseOrderingRequestIdentity,
};
use crate::temporal::BridgeTemporalTruthViewBasis;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeMixedCauseOrderingLaneKind {
    Authoritative,
    Preview,
}

impl BridgeMixedCauseOrderingLaneKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Authoritative => "authoritative",
            Self::Preview => "preview",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeMixedCauseOrderingInput {
    TruthPatch(BridgeCommittedPatchEnvelope),
    Live(Arc<crate::facade::BridgeLiveDelivery>),
    Temporal(BridgeMixedCauseTemporalInput),
    AsyncCompletion(AdmittedBridgeAsyncCompletion),
    AsyncDeniedCompletion(BridgeAsyncDeniedCompletion),
    AsyncClassifiedDeniedCompletion(BridgeAsyncClassifiedDeniedCompletion),
    AsyncRetryLineage(BridgeAsyncRetryLineage),
    AsyncRevalidationLineage(BridgeAsyncRevalidationLineage),
}

impl BridgeMixedCauseOrderingInput {
    pub(crate) fn descriptor(&self) -> String {
        match self {
            Self::Temporal(input) => input.source_identity(),
            Self::Live(delivery) => live_source_identity(delivery),
            Self::TruthPatch(patch) => format!("truth-patch:{}", patch.digest().as_str()),
            Self::AsyncCompletion(completion) => {
                format!("async-completion:{}", completion.digest())
            }
            Self::AsyncDeniedCompletion(completion) => {
                format!("async-denied-completion:{}", completion.digest())
            }
            Self::AsyncClassifiedDeniedCompletion(denied) => {
                format!("async-denied:{}", denied.receipt().digest())
            }
            Self::AsyncRetryLineage(lineage) => format!("async-retry:{}", lineage.digest()),
            Self::AsyncRevalidationLineage(lineage) => {
                format!("async-revalidation:{}", lineage.digest())
            }
        }
    }
}

/// The admitted wake basis and optional sealed patch for an M17 temporal cause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeMixedCauseTemporalInput {
    basis: Arc<crate::temporal::AdmittedBridgeTemporalBasis>,
    patch: Option<crate::input::envelope::BridgeCommittedPatchDigest>,
}

impl BridgeMixedCauseTemporalInput {
    pub fn time_only(basis: Arc<crate::temporal::AdmittedBridgeTemporalBasis>) -> Self {
        Self { basis, patch: None }
    }

    pub fn with_truth_patch(mut self, patch: &BridgeCommittedPatchEnvelope) -> Option<Self> {
        let truth = self.basis.truth_basis().basis();
        let commit = match truth {
            BridgeTemporalTruthViewBasis::Authoritative {
                commit_identity, ..
            }
            | BridgeTemporalTruthViewBasis::BranchHead {
                head_commit_identity: commit_identity,
                ..
            }
            | BridgeTemporalTruthViewBasis::Historical {
                pinned_commit_identity: commit_identity,
                ..
            } => commit_identity,
            BridgeTemporalTruthViewBasis::CdcCursor { .. } => return None,
        };
        if truth.branch_identity() != patch.branch_identity()
            || truth.snapshot_identity() != patch.snapshot_identity()
            || commit != patch.commit_identity()
        {
            return None;
        }
        self.patch = Some(patch.digest().clone());
        Some(self)
    }

    pub(super) fn has_truth_patch(&self) -> bool {
        self.patch.is_some()
    }

    pub(super) fn source_identity(&self) -> String {
        let patch = self.patch.as_ref().map_or("-", |digest| digest.as_str());
        format!("temporal:{}:{patch}", self.basis.identity().as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeMixedCauseOrderingRequest {
    ordering_request_identity: BridgeSubscriptionMixedCauseOrderingRequestIdentity,
    lane_kind: BridgeMixedCauseOrderingLaneKind,
    inputs: Vec<BridgeMixedCauseOrderingInput>,
    counters: BridgeSubscriptionCounters,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeMixedCauseOrderingRequest {
    pub fn new(
        lane_kind: BridgeMixedCauseOrderingLaneKind,
        inputs: Vec<BridgeMixedCauseOrderingInput>,
    ) -> Self {
        let mut descriptors = inputs
            .iter()
            .map(BridgeMixedCauseOrderingInput::descriptor)
            .collect::<Vec<_>>();
        descriptors.sort();
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-mixed-cause-ordering-request|lane={}|inputs={}",
            lane_kind.as_str(),
            descriptors.join(","),
        ));
        let digest = canonical_digest(&canonical_basis);
        Self {
            ordering_request_identity:
                BridgeSubscriptionMixedCauseOrderingRequestIdentity::admit_bridge_owned(
                    digest.for_domain("bridge-mixed-cause-ordering-request-id"),
                ),
            lane_kind,
            inputs,
            counters: BridgeSubscriptionCounters::from_mixed_cause_ordering_request(),
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-mixed-cause-ordering-request")),
        }
    }

    pub fn ordering_request_identity(
        &self,
    ) -> &BridgeSubscriptionMixedCauseOrderingRequestIdentity {
        &self.ordering_request_identity
    }

    pub fn lane_kind(&self) -> BridgeMixedCauseOrderingLaneKind {
        self.lane_kind
    }

    pub fn inputs(&self) -> &[BridgeMixedCauseOrderingInput] {
        &self.inputs
    }

    pub fn counters(&self) -> &BridgeSubscriptionCounters {
        &self.counters
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}

pub(super) fn live_source_identity(delivery: &crate::facade::BridgeLiveDelivery) -> String {
    use crate::facade::BridgeLiveDeliveryCause;
    match delivery.cause() {
        BridgeLiveDeliveryCause::Relational(basis) => {
            format!("relational-patch:{}:{}", basis.commit.0, basis.position.0)
        }
        BridgeLiveDeliveryCause::Signal(nodes) => format!(
            "signal:{:?}:{}:{nodes:?}",
            delivery.stream(),
            delivery.sequence()
        ),
    }
}
