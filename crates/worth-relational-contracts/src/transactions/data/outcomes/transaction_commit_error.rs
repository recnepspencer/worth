use crate::internal_port::publication::data::publication_error::PublicationErrorOwnerPort as _;
use serde::{Deserialize, Serialize};

use crate::durability::medium::publication_refusal::RelationalDurablePublicationRefusal as Refusal;
use crate::errors::data::ErrorContext;
use crate::mvcc::publication::outcome::refusals::RelationalPublicationDenial as PublicationDenial;
use crate::publication::data::publication_error::PublicationError;
use crate::transactions::data::commit_log::CommitLog;

use crate::transactions::data::outcomes::commit_conflict::CommitConflict;
use crate::transactions::data::outcomes::commit_preparation::CommitPreparationError;
use crate::transactions::data::outcomes::conflict_class::ConflictClass;
use crate::validation::data::results::InvariantViolationFields;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitExecutionDenialKind {
    Cause(crate::execution::denial_cause::RelationalExecutionDenialCause),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitExecutionDenial {
    pub kind: CommitExecutionDenialKind,
    pub partition_identity: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransactionCommitError {
    Conflict {
        error: CommitConflict,
        commit_log: CommitLog,
    },
    Publication {
        error: PublicationError,
        commit_log: CommitLog,
    },
    Preparation {
        error: CommitPreparationError,
        commit_log: CommitLog,
    },
    #[serde(skip)]
    Execution {
        denial: CommitExecutionDenial,
        context: ErrorContext,
        commit_log: CommitLog,
    },
    Interrupted {
        interruption:
            crate::runtime::operation_control::interruption_event::RelationalInterruptionEvent,
        context: ErrorContext,
        commit_log: CommitLog,
    },
    #[serde(skip)]
    PublicationDenied {
        denial: crate::mvcc::publication::outcome::refusals::RelationalPublicationDenial,
        context: ErrorContext,
        commit_log: CommitLog,
    },
    #[serde(skip)]
    PublicationDeferred {
        deferred: crate::mvcc::publication::outcome::refusals::RelationalPublicationDeferred,
        context: ErrorContext,
        commit_log: CommitLog,
    },
    #[serde(skip)]
    PublicationFailed {
        failure: crate::mvcc::publication::outcome::failure::RelationalPublicationFailure,
        context: ErrorContext,
        commit_log: CommitLog,
    },
    /// The durable medium could not say whether this commit became durable.
    /// It was not installed, and the runtime refuses later publications until
    /// it is reopened; the reopened home resolves this position's fate.
    #[serde(skip)]
    DurabilityUnresolved {
        unresolved: crate::durability::medium::unresolved::RelationalDurabilityUnresolved,
        context: ErrorContext,
        commit_log: CommitLog,
    },
}

impl TransactionCommitError {
    pub fn conflict(error: CommitConflict) -> Self {
        Self::Conflict {
            error,
            commit_log: CommitLog::new(),
        }
    }

    pub fn publication(error: PublicationError) -> Self {
        Self::Publication {
            error,
            commit_log: CommitLog::new(),
        }
    }

    /// The original invariant evidence from conflict or publication validation.
    pub fn invariant_violation_fields(&self) -> Option<&InvariantViolationFields> {
        match self {
            Self::Conflict { error, .. } => match &error.class {
                ConflictClass::InvariantViolation { fields, .. } => Some(fields),
                _ => None,
            },
            Self::Publication { error, .. } => error
                .invariant_violation()
                .map(|violation| &violation.fields),
            _ => None,
        }
    }

    /// Typed persistent-naming refusal, when name minting or collision guards
    /// stopped this commit before seal.
    pub fn lineage_name_denial_ref(&self) -> Option<&crate::lineage::data::LineageNameDenial> {
        match self {
            Self::Publication { error, .. } => error.lineage_name_denial(),
            _ => None,
        }
    }

    pub fn preparation(error: CommitPreparationError) -> Self {
        Self::Preparation {
            error,
            commit_log: CommitLog::new(),
        }
    }

    pub fn interrupted(
        interruption: crate::runtime::operation_control::interruption_event::RelationalInterruptionEvent,
    ) -> Self {
        let operation = match interruption.boundary() {
            crate::runtime::operation_control::interruption_event::RelationalInterruptionBoundary::ProposalValidation => {
                crate::errors::data::ErrorOperation::Validate
            }
            crate::runtime::operation_control::interruption_event::RelationalInterruptionBoundary::CandidatePreparation => {
                crate::errors::data::ErrorOperation::Commit
            }
            _ => crate::errors::data::ErrorOperation::Publish,
        };
        Self::Interrupted {
            interruption,
            context: ErrorContext::new(
                crate::errors::data::RelationalSubsystem::Transaction,
                operation,
            ),
            commit_log: CommitLog::new(),
        }
    }

    pub fn with_commit_log(self, commit_log: CommitLog) -> Self {
        match self {
            Self::Conflict { error, .. } => Self::Conflict { error, commit_log },
            Self::Publication { error, .. } => Self::Publication { error, commit_log },
            Self::Preparation { error, .. } => Self::Preparation { error, commit_log },
            Self::Execution {
                denial, context, ..
            } => Self::Execution {
                denial,
                context,
                commit_log,
            },
            Self::Interrupted {
                interruption,
                context,
                ..
            } => Self::Interrupted {
                interruption,
                context,
                commit_log,
            },
            Self::PublicationDenied {
                denial, context, ..
            } => Self::PublicationDenied {
                denial,
                context,
                commit_log,
            },
            Self::PublicationDeferred {
                deferred, context, ..
            } => Self::PublicationDeferred {
                deferred,
                context,
                commit_log,
            },
            Self::PublicationFailed {
                failure, context, ..
            } => Self::PublicationFailed {
                failure,
                context,
                commit_log,
            },
            Self::DurabilityUnresolved {
                unresolved,
                context,
                ..
            } => Self::DurabilityUnresolved {
                unresolved,
                context,
                commit_log,
            },
        }
    }

    pub fn context(&self) -> &ErrorContext {
        match self {
            Self::Conflict { error, .. } => &error.context,
            Self::Publication { error, .. } => &error.context,
            Self::Preparation { error, .. } => error.context(),
            Self::Execution { context, .. } => context,
            Self::Interrupted { context, .. } => context,
            Self::PublicationDenied { context, .. }
            | Self::PublicationDeferred { context, .. }
            | Self::PublicationFailed { context, .. }
            | Self::DurabilityUnresolved { context, .. } => context,
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Conflict { error, .. } => error.detail(),
            Self::Publication { error, .. } => error.detail.clone(),
            Self::Preparation { error, .. } => error.detail(),
            Self::Execution { denial, .. } => {
                format!("commit preparation execution stopped: {denial:?}")
            }
            Self::Interrupted { interruption, .. } => {
                format!("operation interrupted before effect: {interruption:?}")
            }
            Self::PublicationDenied {
                denial:
                    PublicationDenial::DurablePublicationRefused(Refusal::ProvenNoEffect(failure)),
                ..
            } => format!("branch publication denied: {}", failure.explanation()),
            Self::PublicationDenied { denial, .. } => {
                format!("branch publication denied: {denial:?}")
            }
            Self::PublicationDeferred { deferred, .. } => {
                format!("branch publication deferred: {deferred:?}")
            }
            Self::PublicationFailed { failure, .. } => {
                format!(
                    "branch publication failed before movement: {}",
                    failure.detail()
                )
            }
            Self::DurabilityUnresolved { unresolved, .. } => format!(
                "durable publication of {} is unresolved: {}",
                unresolved.subject(),
                unresolved.detail()
            ),
        }
    }

    pub fn commit_log(&self) -> &CommitLog {
        match self {
            Self::Conflict { commit_log, .. } => commit_log,
            Self::Publication { commit_log, .. } => commit_log,
            Self::Preparation { commit_log, .. } => commit_log,
            Self::Execution { commit_log, .. } => commit_log,
            Self::Interrupted { commit_log, .. } => commit_log,
            Self::PublicationDenied { commit_log, .. }
            | Self::PublicationDeferred { commit_log, .. }
            | Self::PublicationFailed { commit_log, .. }
            | Self::DurabilityUnresolved { commit_log, .. } => commit_log,
        }
    }

    /// The unresolved durable publication, when that is why this commit stopped.
    pub fn durability_unresolved_fate(
        &self,
    ) -> Option<&crate::durability::medium::unresolved::RelationalDurabilityUnresolved> {
        match self {
            Self::DurabilityUnresolved { unresolved, .. } => Some(unresolved),
            _ => None,
        }
    }

    pub fn commit_summary(&self) -> &crate::transactions::data::commit_log::CommitSummary {
        self.commit_log().summary()
    }
}

impl From<CommitConflict> for TransactionCommitError {
    fn from(error: CommitConflict) -> Self {
        Self::conflict(error)
    }
}

fn publication_context() -> ErrorContext {
    ErrorContext::new(
        crate::errors::data::RelationalSubsystem::Transaction,
        crate::errors::data::ErrorOperation::Publish,
    )
}

pub fn origin_denial(detail: impl Into<String>) -> TransactionCommitError {
    TransactionCommitError::publication(
        crate::publication::data::publication_error::PublicationError::new(
            crate::publication::bundle::publication_status::PublicationStage::BundleAssembly,
            detail,
        ),
    )
}

/// Operations used by the Relational owners.
pub trait TransactionCommitErrorOwnerPort: Sized {
    fn lineage_name_denial(denial: crate::lineage::data::LineageNameDenial) -> Self;
    fn execution(denial: CommitExecutionDenial) -> Self;
    fn publication_denied(
        denial: crate::mvcc::publication::outcome::refusals::RelationalPublicationDenial,
    ) -> Self;
    fn publication_deferred(
        deferred: crate::mvcc::publication::outcome::refusals::RelationalPublicationDeferred,
    ) -> Self;
    fn publication_failed(
        failure: crate::mvcc::publication::outcome::failure::RelationalPublicationFailure,
    ) -> Self;
    fn durability_unresolved(
        unresolved: crate::durability::medium::unresolved::RelationalDurabilityUnresolved,
    ) -> Self;
}

impl TransactionCommitErrorOwnerPort for TransactionCommitError {
    fn lineage_name_denial(denial: crate::lineage::data::LineageNameDenial) -> Self {
        Self::publication(PublicationError::from_lineage_name_denial(denial))
    }

    fn execution(denial: CommitExecutionDenial) -> Self {
        Self::Execution {
            denial,
            context: ErrorContext::new(
                crate::errors::data::RelationalSubsystem::Transaction,
                crate::errors::data::ErrorOperation::Commit,
            ),
            commit_log: CommitLog::new(),
        }
    }

    fn publication_denied(
        denial: crate::mvcc::publication::outcome::refusals::RelationalPublicationDenial,
    ) -> Self {
        Self::PublicationDenied {
            denial,
            context: publication_context(),
            commit_log: CommitLog::new(),
        }
    }

    fn publication_deferred(
        deferred: crate::mvcc::publication::outcome::refusals::RelationalPublicationDeferred,
    ) -> Self {
        Self::PublicationDeferred {
            deferred,
            context: publication_context(),
            commit_log: CommitLog::new(),
        }
    }

    fn publication_failed(
        failure: crate::mvcc::publication::outcome::failure::RelationalPublicationFailure,
    ) -> Self {
        Self::PublicationFailed {
            failure,
            context: publication_context(),
            commit_log: CommitLog::new(),
        }
    }

    fn durability_unresolved(
        unresolved: crate::durability::medium::unresolved::RelationalDurabilityUnresolved,
    ) -> Self {
        Self::DurabilityUnresolved {
            unresolved,
            context: publication_context(),
            commit_log: CommitLog::new(),
        }
    }
}
