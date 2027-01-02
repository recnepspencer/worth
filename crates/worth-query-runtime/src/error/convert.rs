//! Map dependency refusals into the opaque [`Error`].

use super::{EmissionOwner, Error, ErrorInner, FormulaFault, RefusedProducer, Violation};

impl From<worth_relational::Error> for Error {
    fn from(error: worth_relational::Error) -> Self {
        use worth_relational::Error as Rel;
        let inner = match error {
            Rel::ReachIncomplete { reach, limit } => ErrorInner::ReachIncomplete { reach, limit },
            Rel::Contended => ErrorInner::Contended {
                attempts: worth_relational::DEFAULT_RACE_RETRY_LIMIT,
            },
            Rel::NameTaken => ErrorInner::BranchName { exists: true },
            Rel::SpeculativeBranches => ErrorInner::SpeculativeBranches,
            Rel::Store(error) => ErrorInner::Store(Box::new(error)),
            Rel::Conflict(worth_relational::ConflictReason::ObservationUnavailable) => {
                ErrorInner::ObservationUnavailable
            }
            Rel::SnapshotStale(commit) => ErrorInner::SnapshotStale { commit },
            Rel::HeadMoved { branch, heads } => ErrorInner::HeadMoved { branch, heads },
            Rel::InvalidInitialOwner(why) => ErrorInner::Unsupported {
                item: "initial_owner",
                why,
            },
            Rel::LeaseChanged => ErrorInner::LeaseChanged,
            Rel::OutcomeUnknown(_) => ErrorInner::Indeterminate,
            Rel::ReleaseUnavailable => ErrorInner::ReleaseUnavailable,
            Rel::ForeignView => ErrorInner::ForeignView,
            Rel::Frozen { owner } => ErrorInner::Frozen { owner },
            Rel::ReductionWithheld => ErrorInner::Withheld {
                field: "reduction input",
            },
            Rel::UnknownEntity(entity) => ErrorInner::NotFound(entity),
            Rel::ProducerOrder { problem, path } => ErrorInner::ProducerOrder { problem, path },
            Rel::ProducerRefused(refused) => return refused_output(*refused),
            Rel::ProducerDefect {
                label,
                subject,
                defect,
            } => ErrorInner::ProducerDefect {
                producer: label.producer,
                subject,
                defect,
            },
            Rel::Authz(refusal) => ErrorInner::Authz(Box::new(refusal)),
            Rel::RuleViolated { rule, message } => {
                ErrorInner::Invariant(Violation::new(rule, message.into()))
            }
            other @ (Rel::Id(_)
            | Rel::Value(_)
            | Rel::BrokenReference(_)
            | Rel::ContestedKey { .. }
            | Rel::TimeUnavailable
            | Rel::DecisionUnavailable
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
            | Rel::LinkedPick { .. }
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
            | Rel::StalePlan(_)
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
            | Rel::Poisoned) => ErrorInner::Relational(Box::new(other)),
        };
        Self::from_inner(inner)
    }
}

fn refused_output(refused: worth_relational::RefusedProducer) -> Error {
    let Some(field) = refused.label.field else {
        return Error::from_inner(ErrorInner::ProducerRefused(Box::new(RefusedProducer::new(
            refused,
        ))));
    };
    match refused.refusal.decode() {
        Ok(cause) => Error::from_inner(ErrorInner::DerivedField {
            row: refused.label.producer,
            field,
            cause,
        }),
        Err(error) => error.into(),
    }
}

impl From<worth_query_decl::Error> for Error {
    fn from(error: worth_query_decl::Error) -> Self {
        let inner = match error {
            worth_query_decl::Error::UnlawfulSummary { reduction, law } => {
                ErrorInner::UnlawfulSummary { reduction, law }
            }
            worth_query_decl::Error::RuleViolated { rule, message } => {
                ErrorInner::Invariant(Violation::new(rule, message.into()))
            }
            worth_query_decl::Error::Withheld { field } => ErrorInner::Withheld { field },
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
            | worth_query_decl::Error::Filter { .. }) => ErrorInner::Declaration(Box::new(other)),
        };
        Self::from_inner(inner)
    }
}

impl From<worth_value::Error> for Error {
    fn from(error: worth_value::Error) -> Self {
        Self::from_inner(ErrorInner::Declaration(Box::new(
            worth_query_decl::Error::Value(error),
        )))
    }
}

impl From<worth_merge::Error> for Error {
    fn from(error: worth_merge::Error) -> Self {
        worth_relational::Error::Merge(error).into()
    }
}

impl From<worth_store::Error> for Error {
    fn from(error: worth_store::Error) -> Self {
        Self::from_inner(ErrorInner::Store(Box::new(error)))
    }
}

impl From<worth_authz::Error> for Error {
    fn from(error: worth_authz::Error) -> Self {
        Self::from_inner(ErrorInner::Authz(Box::new(error)))
    }
}

impl From<worth_exec::Error> for Error {
    fn from(error: worth_exec::Error) -> Self {
        Self::from_inner(ErrorInner::Exec(error))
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
        let inner = match error {
            SettleError::Declaration(error) => return Self::from(*error),
            SettleError::Relational(error) => return Self::from(*error),
            SettleError::DerivedWrite { row, field } => ErrorInner::Write(super::WriteViolation {
                action: "settlement",
                entity: row,
                field: Some(field),
                verb: worth_query_decl::lowering::EditVerb::Set,
                reason: super::WriteReason::Derived,
            }),
            SettleError::Unsupported { item, why } => ErrorInner::Unsupported { item, why },
            SettleError::Undeclared { name } => ErrorInner::Undeclared { name },
            SettleError::UnlawfulSummary { reduction, law } => {
                ErrorInner::UnlawfulSummary { reduction, law }
            }
            SettleError::Schema { producer, root } => ErrorInner::Schema { producer, root },
            SettleError::EmissionOwner {
                producer,
                table,
                root,
                required,
            } => ErrorInner::EmissionOwner(Box::new(EmissionOwner {
                producer,
                table,
                root,
                required,
            })),
            SettleError::ReleaseUnavailable => ErrorInner::ReleaseUnavailable,
            SettleError::UnconfinedRead => ErrorInner::UnconfinedRead,
            SettleError::RecipeBinding { recipe } => ErrorInner::RecipeBinding {
                recipe,
                reason: super::RecipeBinding::Missing,
            },
            SettleError::ProducerUnregistered { producer } => {
                ErrorInner::ProducerUnregistered { producer }
            }
            SettleError::Formula {
                entity,
                field,
                span,
                reason,
            } => ErrorInner::Formula(FormulaFault::new(entity, field, span, reason)),
        };
        Self::from_inner(inner)
    }
}

impl From<super::WriteViolation> for Error {
    fn from(violation: super::WriteViolation) -> Self {
        Self::from_inner(ErrorInner::Write(violation))
    }
}
