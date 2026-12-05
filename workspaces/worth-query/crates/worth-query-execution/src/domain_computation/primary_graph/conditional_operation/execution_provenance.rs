use super::application_operation_reentry as reentry;
use super::signal_decision_reentry::{
    WorthQueryRetainedConditionalDecision, WorthQueryRetainedConditionalWake,
};
use crate::domain_computation::primary_graph as graph;
use crate::domain_computation::primary_graph::conditional_operation::signal_decision_reentry::ConditionalWakeProgress as Progress;
use classification::WorthQueryConditionalExecutionCause as Cause;
use worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind as AuthorizationKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenialKind as PrincipalKind;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
use worth_query_execution_lineage::facade::primary_graph::invariant_projection::WorthQueryInvariantProjectionDenialKind as InvariantKind;

use worth_query_execution_lineage::facade::domain_computation::primary_graph::conditional_operation::execution_provenance::classification;
mod commit_cause;
pub(in crate::domain_computation::primary_graph::conditional_operation) use classification::signal_decision;
pub use classification::{
    WorthQueryConditionalExecutionCause, WorthQueryConditionalExecutionTerminal,
};
use commit_cause::application_commit_cause;

/// Descriptive, non-authorizing lineage for one temporal wake processed by an
/// observed clock reading.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryConditionalExecutionProvenance {
    intent_identity: String,
    intent_revision: u64,
    due_coordinate: u64,
    signal_scheduled_ordinal: u64,
    signal_ready_ordinal: u64,
    signal_decision: Option<WorthQueryConditionalSignalDecision>,
    previous_temporal_value: Option<worth_signal::facade::TemporalPreviousValueReference>,
    application_attempt_ordinal: Option<u64>,
    terminal: WorthQueryConditionalExecutionTerminal,
    cause: Option<WorthQueryConditionalExecutionCause>,
    managed_cleanup_run_identity: Option<String>,
    published_commit: Option<worth_foundational::facade::DurableCompositeCommitIdentity>,
    canonical_work: worth_query_installation::facade::WorthQueryCanonicalWorkPhases,
}

impl WorthQueryConditionalExecutionProvenance {
    pub fn intent_identity(&self) -> &str {
        &self.intent_identity
    }
    pub fn intent_revision(&self) -> u64 {
        self.intent_revision
    }
    pub fn due_coordinate(&self) -> u64 {
        self.due_coordinate
    }
    pub fn signal_scheduled_ordinal(&self) -> u64 {
        self.signal_scheduled_ordinal
    }
    pub fn signal_ready_ordinal(&self) -> u64 {
        self.signal_ready_ordinal
    }
    pub fn signal_decision(&self) -> Option<WorthQueryConditionalSignalDecision> {
        self.signal_decision
    }
    /// Signal's settled value before this wake evaluated.
    pub fn previous_temporal_value(
        &self,
    ) -> Option<&worth_signal::facade::TemporalPreviousValueReference> {
        self.previous_temporal_value.as_ref()
    }

    pub fn application_attempt_ordinal(&self) -> Option<u64> {
        self.application_attempt_ordinal
    }
    pub fn terminal(&self) -> WorthQueryConditionalExecutionTerminal {
        self.terminal
    }

    pub fn cause(&self) -> Option<WorthQueryConditionalExecutionCause> {
        self.cause.clone()
    }

    /// Native failed terminal or actual release-receipt identity; descriptive only.
    pub fn managed_cleanup_run_identity(&self) -> Option<&str> {
        self.managed_cleanup_run_identity.as_deref()
    }

    /// The original published World occurrence when this wake committed or
    /// resolved to an already-published original.
    pub fn published_commit(
        &self,
    ) -> Option<&worth_foundational::facade::DurableCompositeCommitIdentity> {
        self.published_commit.as_ref()
    }

    pub const fn canonical_work(
        &self,
    ) -> worth_query_installation::facade::WorthQueryCanonicalWorkPhases {
        self.canonical_work
    }
}

pub(super) fn execution_provenance(
    wakes: &[WorthQueryRetainedConditionalWake],
) -> Vec<WorthQueryConditionalExecutionProvenance> {
    wakes
        .iter()
        .map(|wake| WorthQueryConditionalExecutionProvenance {
            intent_identity: wake.due.intent_identity().as_str().to_string(),
            intent_revision: wake.due.revision(),
            due_coordinate: wake.due.due_coordinate(),
            signal_scheduled_ordinal: wake.due.signal_scheduled_ordinal(),
            signal_ready_ordinal: wake.due.signal_ready_ordinal(),
            signal_decision: wake.last_signal_decision,
            previous_temporal_value: match &wake.decision {
                WorthQueryRetainedConditionalDecision::Evaluated(evidence, _) => evidence
                    .retain_causal_observation()
                    .previous_temporal_value()
                    .cloned(),
                _ => None,
            },
            application_attempt_ordinal: wake.application_attempted.then_some(wake.attempt),
            terminal: terminal(&wake.decision),
            cause: cause(&wake.decision),
            managed_cleanup_run_identity: match wake.decision.progress() {
                Some(Progress::CleanupRequired(cleanup)) => Some(cleanup.run_identity().to_owned()),
                _ => None,
            },
            published_commit: match wake.decision.progress() {
                Some(Progress::Committed(commit) | Progress::AlreadyCommitted(commit)) => *commit,
                _ => None,
            },
            canonical_work: worth_query_installation::facade::WorthQueryCanonicalWorkPhases::new(
                worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
                wake.application_admission_canonical_work,
                worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
                worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
                worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
            ),
        })
        .collect()
}

fn cause(
    decision: &WorthQueryRetainedConditionalDecision,
) -> Option<WorthQueryConditionalExecutionCause> {
    use super::application_operation_reentry::{
        WorthQueryTemporalAdmissionTerminalFailure as Admission,
        WorthQueryTemporalControlStop as Control, WorthQueryTemporalTerminalFailure as Terminal,
    };
    use super::signal_decision_reentry::WorthQueryOperationBackpressureCause as Backpressure;
    use super::signal_decision_reentry::WorthQueryRetainedConditionalDecision as Decision;
    use graph::WorthQueryApplicationCommitDenialKind as CommitKind;
    use worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage as Stage;
    let progress = match decision {
        Decision::Evaluated(_, progress) => progress,
        Decision::Failed(denial) => return Some(Cause::BridgeConditional(denial.kind())),
        Decision::InterruptedDuringReentry => return Some(Cause::InterruptedDuringReentry),
    };
    match progress {
        Progress::ExecutionControlRetryable(kind) => Some(Cause::ApplicationExecutionDenied {
            stage: Stage::ProviderCommit,
            cause: Err(*kind),
        }),
        Progress::TerminalFailure(Terminal::ApplicationExecution { stage, cause }) => {
            Some(Cause::ApplicationExecutionDenied {
                stage: *stage,
                cause: *cause,
            })
        }
        Progress::CommitRetryable(kind) => Some(Cause::ApplicationCommitDenied(*kind)),
        Progress::CleanupRequired(cleanup) => Some(Cause::ManagedCleanupRequired(cleanup.kind())),
        Progress::ProductStale(_) => Some(Cause::ProductHeadChanged),
        Progress::NoEffect(cause) => Some(Cause::NoEffect(*cause)),
        Progress::Backpressured(cause) => match cause {
            Backpressure::ActiveSnapshotCapacityExhausted {
                maximum_active_snapshots,
            } => Some(Cause::ActiveSnapshotCapacityExhausted {
                maximum_active_snapshots: *maximum_active_snapshots,
            }),
            Backpressure::RetentionCapacityExhausted => Some(Cause::RetentionCapacityExhausted),
            Backpressure::ProviderCommit(kind) => provider_commit_cause(kind.clone()),
        },
        Progress::ControlStopped(Control::Cancelled) => Some(Cause::Cancelled),
        Progress::ControlStopped(Control::TimedOut) => Some(Cause::TimedOut),
        Progress::ControlStopped(Control::Authorization(denial)) => {
            Some(authorization_cause(denial))
        }
        Progress::TerminalFailure(Terminal::Admission(Admission::Authorization(denial)))
            if matches!(denial.kind(), AuthorizationKind::Stopped(_)) =>
        {
            Some(authorization_cause(denial))
        }
        Progress::TerminalFailure(Terminal::ApplicationCommit(
            CommitKind::RetentionIdentityExhausted,
        )) => Some(Cause::RetentionIdentityExhausted),
        Progress::TerminalFailure(Terminal::Admission(failure))
            if admission_retention_identity_exhausted(failure) =>
        {
            Some(Cause::RetentionIdentityExhausted)
        }
        Progress::TerminalFailure(Terminal::ApplicationCommit(
            CommitKind::SnapshotIdentityExhausted,
        )) => Some(Cause::SnapshotIdentityExhausted),
        Progress::TerminalFailure(Terminal::Admission(failure))
            if admission_snapshot_identity_exhausted(failure) =>
        {
            Some(Cause::SnapshotIdentityExhausted)
        }
        Progress::TerminalFailure(Terminal::Admission(
            Admission::Principal(_) | Admission::Authorization(_),
        )) => Some(Cause::AuthorizationRefused),
        Progress::TerminalFailure(Terminal::Admission(
            Admission::Entity(_) | Admission::Projection(_) | Admission::Invariant(_),
        )) => Some(Cause::TerminalFailure),
        Progress::TerminalFailure(Terminal::ApplicationCommit(kind)) => {
            Some(application_commit_cause(*kind))
        }
        Progress::TerminalFailure(Terminal::CustomInvariant(denial)) => {
            Some(Cause::CustomInvariant(denial.clone()))
        }
        Progress::ProductUnpublished(_, cause) => Some(Cause::ProductUnpublished(*cause)),
        Progress::Eligible
        | Progress::Suppressed
        | Progress::Deferred
        | Progress::PreparationPending(_)
        | Progress::PreparationRefused(_)
        | Progress::Committed(_)
        | Progress::AlreadyCommitted(_)
        | Progress::RetiredNoEffect => None,
        Progress::Retryable(cause) | Progress::Indeterminate(cause) => {
            Some(Cause::Reentry(cause.clone()))
        }
    }
}

fn provider_commit_cause(kind: graph::WorthQueryApplicationCommitDeferredKind) -> Option<Cause> {
    use graph::WorthQueryApplicationCommitDeferredKind as Kind;
    use worth_relational::facade::mvcc::RelationalPublicationDeferred as Deferred;
    match kind {
        Kind::RelationalDeferred(deferred) => Some(match deferred {
            Deferred::RetentionBackpressure => Cause::RetentionCapacityExhausted,
            Deferred::PatchPositionReservationContended => Cause::PatchPositionReservationContended,
            Deferred::CandidateCapacityExhausted { maximum_candidates } => {
                Cause::CandidateCapacityExhausted { maximum_candidates }
            }
            Deferred::PublishedSnapshotCapacityExhausted { maximum_handles } => {
                Cause::PublishedSnapshotCapacityExhausted { maximum_handles }
            }
            Deferred::CompanionRegistrationPending
            | Deferred::CompanionRebindRequired
            | Deferred::CompanionPreflight(_) => Cause::RelationalDeferred(deferred),
        }),
        Kind::SourceCurrentnessRaced(stop) => Some(Cause::SourceCurrentnessRaced(stop)),
        Kind::RequiredPrerequisitePending(kind) => Some(Cause::RequiredPrerequisitePending(kind)),
    }
}

fn admission_retention_identity_exhausted(
    failure: &super::application_operation_reentry::WorthQueryTemporalAdmissionTerminalFailure,
) -> bool {
    use reentry::WorthQueryTemporalAdmissionTerminalFailure as Admission;
    match failure {
        Admission::Principal(kind) => matches!(
            kind,
            PrincipalKind::Refused(PrincipalRefusal::RetentionIdentityExhausted)
        ),
        Admission::Entity(kind) => matches!(
            kind,
            graph::WorthQueryEntityResolutionRefusalKind::RetentionIdentityExhausted
        ),
        Admission::Authorization(denial) => {
            matches!(
                denial.kind(),
                AuthorizationKind::Refused(AuthorizationRefusal::RetentionIdentityExhausted)
            )
        }
        Admission::Projection(kind) => matches!(
            kind,
            graph::WorthQueryOperationProjectionDenialKind::Authorization(
                AuthorizationKind::Refused(AuthorizationRefusal::RetentionIdentityExhausted)
            ) | graph::WorthQueryOperationProjectionDenialKind::InvariantAdmission(
                InvariantKind::RetentionIdentityExhausted
            )
        ),
        Admission::Invariant(kind) => matches!(kind, InvariantKind::RetentionIdentityExhausted),
    }
}

fn admission_snapshot_identity_exhausted(
    failure: &super::application_operation_reentry::WorthQueryTemporalAdmissionTerminalFailure,
) -> bool {
    use reentry::WorthQueryTemporalAdmissionTerminalFailure as Admission;
    match failure {
        Admission::Principal(kind) => matches!(
            kind,
            PrincipalKind::Refused(PrincipalRefusal::SnapshotIdentityExhausted)
        ),
        Admission::Entity(kind) => matches!(
            kind,
            graph::WorthQueryEntityResolutionRefusalKind::SnapshotIdentityExhausted
        ),
        Admission::Authorization(denial) => {
            matches!(
                denial.kind(),
                AuthorizationKind::Refused(AuthorizationRefusal::SnapshotIdentityExhausted)
            )
        }
        Admission::Projection(kind) => matches!(
            kind,
            graph::WorthQueryOperationProjectionDenialKind::Authorization(
                AuthorizationKind::Refused(AuthorizationRefusal::SnapshotIdentityExhausted)
            ) | graph::WorthQueryOperationProjectionDenialKind::InvariantAdmission(
                InvariantKind::SnapshotIdentityExhausted
            )
        ),
        Admission::Invariant(kind) => matches!(kind, InvariantKind::SnapshotIdentityExhausted),
    }
}

fn terminal(
    decision: &WorthQueryRetainedConditionalDecision,
) -> WorthQueryConditionalExecutionTerminal {
    use WorthQueryConditionalExecutionTerminal as Terminal;
    let Some(progress) = decision.progress() else {
        return Terminal::Failed;
    };
    match progress {
        Progress::Eligible => Terminal::EligibleRetained,
        Progress::Suppressed => Terminal::SuppressedRetained,
        Progress::Deferred => Terminal::DeferredRetained,
        Progress::ExecutionControlRetryable(_)
        | Progress::CommitRetryable(_)
        | Progress::Retryable(_) => Terminal::Retryable,
        Progress::Backpressured(_) => Terminal::DeferredRetained,
        Progress::ControlStopped(_) => Terminal::ControlStopped,
        Progress::TerminalFailure(_) => Terminal::Failed,
        Progress::CleanupRequired(_) | Progress::Indeterminate(_) => Terminal::Indeterminate,
        Progress::PreparationPending(_) => Terminal::Indeterminate,
        Progress::PreparationRefused(_) => Terminal::Failed,
        Progress::ProductUnpublished(_, _) => Terminal::ProductUnpublished,
        Progress::ProductStale(_) => Terminal::ProductStale,
        Progress::NoEffect(_) | Progress::RetiredNoEffect => Terminal::NoEffect,
        Progress::Committed(_) => Terminal::Committed,
        Progress::AlreadyCommitted(_) => Terminal::AlreadyCommitted,
    }
}

fn authorization_cause(
    denial: &worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial,
) -> Cause {
    use crate::domain_computation::WorthQueryProviderSessionControlStopKind as Control;
    match denial.kind() {
        AuthorizationKind::Stopped(Err(Control::Cancelled)) => Cause::Cancelled,
        AuthorizationKind::Stopped(Err(Control::TimedOut)) => Cause::TimedOut,
        AuthorizationKind::Stopped(Ok(kind)) => Cause::ApplicationExecutionDenied {
            stage: worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage::DecisionReadSet,
            cause: Ok(kind),
        },
        AuthorizationKind::Refused(_) => Cause::AuthorizationRefused,
    }
}
