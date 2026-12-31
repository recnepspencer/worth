//! Map dependency refusals to the host surface.
use super::Error;
impl From<worth_relational::Error> for Error {
    fn from(error: worth_relational::Error) -> Self {
        use worth_relational::Error as Rel;
        match error {
            Rel::ReachIncomplete { reach, limit } => Self::ReachIncomplete { reach, limit },
            Rel::Contended => Self::Contended {
                attempts: worth_relational::DEFAULT_RACE_RETRY_LIMIT,
            },
            Rel::NameTaken => Self::BranchName { exists: true },
            Rel::SpeculativeBranches => Self::SpeculativeBranches,
            // One storage-error shape everywhere at the host boundary,
            // whether raised directly or propagated through worth-relational.
            Rel::Store(error) => Self::Store(Box::new(error)),
            Rel::Conflict(worth_relational::ConflictReason::ObservationUnavailable) => {
                Self::ObservationUnavailable
            }
            Rel::SnapshotStale(commit) => Self::SnapshotStale { commit },
            Rel::HeadMoved { branch } => Self::HeadMoved { branch },
            Rel::InvalidInitialOwner(why) => Self::unsupported("initial_owner", why),
            Rel::LeaseChanged => Self::LeaseChanged,
            Rel::ReleaseUnavailable => Self::ReleaseUnavailable,
            Rel::ForeignView => Self::ForeignView,
            Rel::Frozen { owner } => Self::Frozen { owner },
            Rel::ReductionWithheld => Self::Withheld {
                field: "reduction input",
            },
            Rel::UnknownEntity(entity) => Self::NotFound(entity),
            Rel::BrokenReference(b) => Self::BrokenReference(b),
            Rel::ContestedKey { row, subject } => Self::ContestedKey { row, subject },
            Rel::ProducerOrder { problem, path } => Self::ProducerOrder { problem, path },
            Rel::ProducerRefused(refused) => refused_output(*refused),
            Rel::ProducerDefect {
                label,
                subject,
                defect,
            } => Self::ProducerDefect {
                producer: label.producer,
                subject,
                defect,
            },
            // One refusal shape for every authority decision, whichever
            // layer made it.
            Rel::Authz(refusal) => Self::Authz(Box::new(refusal)),
            Rel::RuleViolated { rule, message } => Self::Invariant {
                rule,
                message: message.into(),
            },
            other @ (Rel::Id(_)
            | Rel::Value(_)
            | Rel::TimeUnavailable
            | Rel::DecisionUnavailable
            | Rel::OutcomeUnknown(_)
            | Rel::AggregateOverflow
            | Rel::Ptree(_)
            | Rel::Exec(_)
            | Rel::Merge(_)
            | Rel::Signal(_)
            | Rel::IndexSource { .. }
            | Rel::UnknownBranch(_)
            | Rel::UnknownCommit(_)
            | Rel::UnknownTable(_)
            | Rel::UnknownAspect(_)
            | Rel::UnknownRelation(_)
            | Rel::UnknownAction(_)
            | Rel::UnknownEffect(_)
            | Rel::WrongTable { .. }
            | Rel::Shape { .. }
            | Rel::ReservedCluster(_)
            | Rel::EmissionOwner { .. }
            | Rel::MissingRankedFootprint { .. }
            | Rel::Schema(_)
            | Rel::ClassMoveLimit { .. }
            | Rel::Law { .. }
            | Rel::OneOf { .. }
            | Rel::Invariant { .. }
            | Rel::FollowBudget { .. }
            | Rel::StillReferencedByBranches { .. }
            | Rel::Conflict(_)
            | Rel::SharingMoved { .. }
            | Rel::TagMoved
            | Rel::NothingToUndo
            | Rel::NothingToRedo
            | Rel::EffectAlreadySent { .. }
            | Rel::StaleClaim { .. }
            | Rel::EffectClosed { .. }
            | Rel::EffectState { .. }
            | Rel::EffectPinMismatch { .. }
            | Rel::GestureActive(_)
            | Rel::NotAGesture(_)
            | Rel::BranchPinned(_)
            | Rel::MainBranch
            | Rel::MergeConflicts { .. }
            | Rel::AskedThenChanged
            | Rel::StalePlan
            | Rel::ActionPlanSpent
            | Rel::MergePlanChanged
            | Rel::Stage { .. }
            | Rel::DerivedCycle { .. }
            | Rel::CoDisclosedGrant { .. }
            | Rel::Naming(_)
            | Rel::DuplicateBirth { .. }
            | Rel::LineagePostureMismatch { .. }
            | Rel::InvalidMergeKeeper { .. }
            | Rel::UnknownName(_)
            | Rel::DanglingReference { .. }
            | Rel::TopologicalRankCycle { .. }
            | Rel::IdentifiedEdge { .. }
            | Rel::Corrupt(_)
            | Rel::ExpectationFailed { .. }
            | Rel::EffectPosture { .. }
            | Rel::HomeClosed
            | Rel::HoldersRemain(_)
            | Rel::BranchNeedsReconciliation { .. }
            | Rel::UploadFinished
            | Rel::CorruptBlob { .. }
            | Rel::ExternalEffectCannotRewind { .. }
            | Rel::EffectDispatchHeld { .. }
            | Rel::BreakGlass(_)
            | Rel::EnvironmentForkSharesHome { .. }
            | Rel::UnknownBranchPolicy(_)
            | Rel::ApprovalsBypassed(_)
            | Rel::GateRefused { .. }
            | Rel::Poisoned) => Self::Relational(Box::new(other)),
        }
    }
}

/// The platform's own formulas refuse with a cause, every other output with
/// the evidence of its producer.
fn refused_output(refused: worth_relational::RefusedProducer) -> Error {
    let Some(field) = refused.label.field else {
        return Error::ProducerRefused(Box::new(super::RefusedProducer::new(refused)));
    };
    match refused.refusal.decode() {
        Ok(cause) => Error::DerivedField {
            row: refused.label.producer,
            field,
            cause,
        },
        Err(error) => error.into(),
    }
}

impl From<worth_query_decl::Error> for Error {
    fn from(error: worth_query_decl::Error) -> Self {
        match error {
            worth_query_decl::Error::UnlawfulSummary { reduction, law } => {
                Self::UnlawfulSummary { reduction, law }
            }
            worth_query_decl::Error::RuleViolated { rule, message } => Self::Invariant {
                rule,
                message: message.into(),
            },
            worth_query_decl::Error::Withheld { field } => Self::Withheld { field },
            other @ (worth_query_decl::Error::Value(_)
            | worth_query_decl::Error::InvalidName { .. }
            | worth_query_decl::Error::DuplicateName { .. }
            | worth_query_decl::Error::Undeclared { .. }
            | worth_query_decl::Error::TableCollision { .. }
            | worth_query_decl::Error::InvalidDeclaration { .. }
            | worth_query_decl::Error::FieldKind { .. }
            | worth_query_decl::Error::MissingField { .. }
            | worth_query_decl::Error::WrongTable { .. }
            | worth_query_decl::Error::QueryRequiresIndex { .. }
            | worth_query_decl::Error::Interrupted { .. }
            | worth_query_decl::Error::RuleBinding { .. }
            | worth_query_decl::Error::Filter { .. }) => Self::Declaration(Box::new(other)),
        }
    }
}

impl From<worth_value::Error> for Error {
    fn from(error: worth_value::Error) -> Self {
        Self::Declaration(Box::new(worth_query_decl::Error::Value(error)))
    }
}

impl From<worth_merge::Error> for Error {
    fn from(error: worth_merge::Error) -> Self {
        worth_relational::Error::Merge(error).into()
    }
}

impl From<worth_store::Error> for Error {
    fn from(error: worth_store::Error) -> Self {
        Self::Store(Box::new(error))
    }
}

impl From<worth_authz::Error> for Error {
    fn from(error: worth_authz::Error) -> Self {
        Self::Authz(Box::new(error))
    }
}

impl From<worth_exec::Error> for Error {
    fn from(error: worth_exec::Error) -> Self {
        Self::Exec(error)
    }
}

impl<T> From<std::sync::PoisonError<T>> for Error {
    fn from(_: std::sync::PoisonError<T>) -> Self {
        worth_relational::Error::Poisoned.into()
    }
}

impl From<worth_query_settle::SettleError> for Error {
    fn from(error: worth_query_settle::SettleError) -> Self {
        use worth_query_settle::SettleError;
        match error {
            SettleError::Declaration(error) => Self::from(*error),
            SettleError::Relational(error) => Self::from(*error),
            SettleError::Unsupported { item, why } => Self::Unsupported { item, why },
            SettleError::Undeclared { name } => Self::Undeclared { name },
            SettleError::UnlawfulSummary { reduction, law } => {
                Self::UnlawfulSummary { reduction, law }
            }
            SettleError::Schema { producer, root } => Self::Schema { producer, root },
            SettleError::EmissionOwner {
                producer,
                table,
                root,
                required,
            } => Self::EmissionOwner(Box::new(crate::EmissionOwner {
                producer,
                table,
                root,
                required,
            })),
            SettleError::ReleaseUnavailable => Self::ReleaseUnavailable,
            SettleError::UnconfinedRead => Self::UnconfinedRead,
            SettleError::RecipeBinding { recipe } => Self::RecipeBinding { recipe },
            SettleError::ProducerUnregistered { producer } => {
                Self::ProducerUnregistered { producer }
            }
            SettleError::Formula {
                entity,
                field,
                span,
                reason,
            } => Self::Formula {
                entity,
                field,
                span,
                reason,
            },
        }
    }
}
