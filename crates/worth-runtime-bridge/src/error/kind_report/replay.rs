use super::{BridgeErrorKind, *};
use worth_execution::report::{DenialClass::*, Disposition::*};

impl BridgeErrorKind for BridgeReplayErrorKind {
    fn report(&self) -> (DenialClass, Disposition, &'static str) {
        match self {
            Self::ObservationRead(_) => (Unavailable, Escalate, "bridge.replay.observation_read"),
            Self::CanonicalArtifactCoherenceFailure => (
                Invariant,
                Escalate,
                "bridge.replay.canonical_artifact_coherence_failure",
            ),
            Self::HistoricalEvaluationDeclarationMismatch => (
                Conflict,
                Final,
                "bridge.replay.historical_evaluation_declaration_mismatch",
            ),
            Self::HistoricalEvaluationPolicyMismatch => (
                Conflict,
                Final,
                "bridge.replay.historical_evaluation_policy_mismatch",
            ),
            Self::HistoricalEvaluationAuthorityMismatch => (
                Authorization,
                Reauthorize,
                "bridge.replay.historical_evaluation_authority_mismatch",
            ),
        }
    }

    fn summary(&self) -> &'static str {
        "Bridge could not complete replay."
    }
}
