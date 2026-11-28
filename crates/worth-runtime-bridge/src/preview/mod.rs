use crate::facade::{
    BridgeDeliveryError, BridgeDeliveryErrorKind, BridgeTruthViewEvaluation,
    BridgeTruthViewEvaluationRequest, RuntimeBridge, SnapshotReadPacket, TruthBranchIdentity,
    TruthSnapshotIdentity,
};
use crate::identity::{BridgeIdentity, PreviewSessionIdentityTag};
use worth_execution::ExecutionRequest;

mod liveness;
mod signal_branch;
use liveness::BridgePreviewSessionLivenessOwner;
pub use liveness::{BridgePreviewSessionLivenessGuard, BridgePreviewSessionLivenessObserver};

pub type BridgePreviewSessionIdentity = BridgeIdentity<PreviewSessionIdentityTag>;
pub use signal_branch::BridgeSignalBranchIdentity;

/// The Relational and Signal branches participating in a preview. The owner
/// of each runtime supplies its branch. Binding them does not fork either.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgePreviewBranchBinding {
    relational: TruthBranchIdentity,
    signal: BridgeSignalBranchIdentity,
}

impl BridgePreviewBranchBinding {
    pub fn new(relational: TruthBranchIdentity, signal: BridgeSignalBranchIdentity) -> Self {
        Self { relational, signal }
    }

    pub fn relational(&self) -> &TruthBranchIdentity {
        &self.relational
    }

    pub fn signal(&self) -> &BridgeSignalBranchIdentity {
        &self.signal
    }
}

/// Owns the lifetime of a preview pinned to one Relational snapshot.
///
/// ```
/// use worth_runtime_bridge::facade::BridgePreviewSessionHandle;
/// fn assert_send_sync<T: Send + Sync>() {}
/// assert_send_sync::<BridgePreviewSessionHandle>();
/// ```
#[derive(Debug)]
pub struct BridgePreviewSessionHandle {
    liveness: BridgePreviewSessionLivenessOwner,
    runtime_key: u64,
    branches: BridgePreviewBranchBinding,
    snapshot: TruthSnapshotIdentity,
    retained_source: Option<std::sync::Arc<crate::facade::RelationalBridgeObservationLease>>,
}

/// Evidence that the exact preview session was finished for readmission.
/// Authoritative publication requires admission by the publication owner.
#[derive(Debug)]
pub struct FinishedBridgePreviewSession(BridgePreviewSessionLivenessObserver);

impl FinishedBridgePreviewSession {
    pub fn session_identity(&self) -> &BridgePreviewSessionIdentity {
        self.0.session_identity()
    }
}

impl RuntimeBridge {
    /// Bind an existing branch pair and its selected preview snapshot.
    pub fn begin_preview(
        &self,
        identity: BridgePreviewSessionIdentity,
        branches: BridgePreviewBranchBinding,
        snapshot: TruthSnapshotIdentity,
    ) -> BridgePreviewSessionHandle {
        BridgePreviewSessionHandle {
            liveness: BridgePreviewSessionLivenessOwner::new(identity),
            runtime_key: self.signal_runtime_key,
            branches,
            snapshot,
            retained_source: None,
        }
    }
    /// Bind a preview and retain its admitted Relational snapshot for its lifetime.
    pub fn begin_retained_preview(
        &self,
        identity: BridgePreviewSessionIdentity,
        branches: BridgePreviewBranchBinding,
        source: std::sync::Arc<crate::facade::RelationalBridgeObservationLease>,
    ) -> BridgePreviewSessionHandle {
        let mut session = self.begin_preview(identity, branches, *source.snapshot_identity());
        session.retained_source = Some(source);
        session
    }
    /// Materialize the current main and the pinned preview with the same read
    /// packet so the caller can compare their Relational values.
    pub fn compare_to_main(
        &self,
        preview: &BridgePreviewSessionHandle,
        main: TruthBranchIdentity,
        packet: SnapshotReadPacket,
        execution: ExecutionRequest<'_, '_>,
    ) -> Result<(BridgeTruthViewEvaluation, BridgeTruthViewEvaluation), BridgeDeliveryError> {
        if preview.runtime_key != self.signal_runtime_key {
            return Err(BridgeDeliveryError::new(
                BridgeDeliveryErrorKind::HistoricalBranchMismatch,
                "preview belongs to a different Bridge runtime",
            ));
        }
        crate::execution_contact::admit(execution).map_err(|cause| {
            BridgeDeliveryError::new(
                BridgeDeliveryErrorKind::ExecutionDenied(cause),
                cause.label(),
            )
        })?;
        if let Some(source) = (self.snapshot_read_source.as_ref() as &dyn std::any::Any)
            .downcast_ref::<crate::facade::RuntimeBridgeRelationalSource>()
            && !source
                .snapshot_matches_branch(&preview.snapshot, preview.branches.relational())
                .map_err(|error| {
                    BridgeDeliveryError::new(error.delivery_kind(), error.to_string())
                })?
        {
            return Err(BridgeDeliveryError::new(
                BridgeDeliveryErrorKind::HistoricalBranchMismatch,
                "preview snapshot belongs to a different Relational branch",
            ));
        }
        let main = self.evaluate(
            BridgeTruthViewEvaluationRequest::for_branch_head(main)
                .with_read_packet(packet.clone()),
            execution,
        )?;
        let preview = self.evaluate(
            BridgeTruthViewEvaluationRequest::for_branch_snapshot(
                preview.branches.relational().clone(),
                preview.snapshot.clone(),
            )
            .with_read_packet(packet),
            execution,
        )?;
        Ok((main, preview))
    }
}

impl BridgePreviewSessionHandle {
    /// Release the snapshot pin when its product branch begins retirement.
    /// The session stays live until its owner finishes or discards it.
    pub fn release_retained_source(&mut self) {
        self.retained_source = None;
    }

    pub fn session_identity(&self) -> &BridgePreviewSessionIdentity {
        self.liveness.session_identity()
    }

    pub fn liveness_observer(&self) -> BridgePreviewSessionLivenessObserver {
        self.liveness.observer()
    }

    pub fn branches(&self) -> &BridgePreviewBranchBinding {
        &self.branches
    }

    pub fn snapshot_identity(&self) -> &TruthSnapshotIdentity {
        &self.snapshot
    }

    /// Bind the specialist activation descriptor to this preview's exact basis.
    pub fn activate_subscription(
        &self,
        ready: crate::facade::BridgeSubscriptionActivationReady,
    ) -> Option<crate::facade::BridgePreviewActiveSubscription> {
        let basis = ready.admitted().basis_binding();
        if basis.snapshot_identity() != &self.snapshot
            || basis
                .branch_identity()
                .is_some_and(|branch| branch != self.branches.relational())
        {
            return None;
        }
        Some(crate::facade::BridgePreviewActiveSubscription::bind(
            ready,
            crate::facade::BridgeSubscriptionPreviewBasisBinding::from_session(self),
        ))
    }

    pub fn discard(self) {}

    pub fn finish(self) -> FinishedBridgePreviewSession {
        FinishedBridgePreviewSession(self.liveness.observer())
    }
}

impl BridgePreviewSessionIdentity {
    pub fn from_stable_name(value: impl Into<std::sync::Arc<str>>) -> Self {
        Self::admit_bridge_owned(value)
    }
}
