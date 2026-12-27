//! Map dependency refusals to the host surface.
use super::Error;
impl From<worth_relational::Error> for Error {
    fn from(error: worth_relational::Error) -> Self {
        use worth_relational::Error as Rel;
        match error {
            Rel::Contended => Self::Contended {
                attempts: worth_relational::DEFAULT_RACE_RETRY_LIMIT,
            },
            Rel::NameTaken => Self::BranchName { exists: true },
            Rel::SpeculativeBranches => Self::SpeculativeBranches,
            Rel::Store(
                error @ (worth_store::Error::ArchiveBehind
                | worth_store::Error::ArchivePressure
                | worth_store::Error::ArchiveDiverged
                | worth_store::Error::ReplicaRole
                | worth_store::Error::ArchiveState
                | worth_store::Error::ArchiveLimit { .. }
                | worth_store::Error::OutsideCoverage),
            ) => Self::from(error),
            Rel::Store(error @ worth_store::Error::BackupIndeterminate { .. }) => Self::from(error),
            Rel::Store(error @ worth_store::Error::LeaseMissing { .. }) => Self::from(error),
            Rel::Conflict(worth_relational::ConflictReason::ObservationUnavailable) => {
                Self::ObservationUnavailable
            }
            Rel::SnapshotStale(commit) => Self::SnapshotStale { commit },
            Rel::HeadMoved { branch } => Self::HeadMoved { branch },
            Rel::InvalidInitialOwner(why) => Self::unsupported("initial_owner", why),
            Rel::LeaseChanged => Self::LeaseChanged,
            Rel::ReleaseUnavailable => Self::ReleaseUnavailable,
            Rel::ForeignView => Self::ForeignView,
            Rel::UnknownEntity(entity) => Self::NotFound(entity),
            Rel::ProducerStageCycle => Self::ProducerStageCycle,
            Rel::Producer(reason) => Self::ProducerRefused {
                reason: reason.into(),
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
            | Rel::Store(_)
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
            | Rel::Schema(_)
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

impl From<worth_query_decl::Error> for Error {
    fn from(error: worth_query_decl::Error) -> Self {
        match error {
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
        if let worth_store::Error::ArchiveBehind = error {
            return Self::ArchiveBehind;
        }
        if let worth_store::Error::ArchivePressure = error {
            return Self::ArchivePressure;
        }
        if let worth_store::Error::ArchiveDiverged = error {
            return Self::ArchiveDiverged;
        }
        if let worth_store::Error::ReplicaRole = error {
            return Self::ReplicaRole;
        }
        if let worth_store::Error::ArchiveState = error {
            return Self::ArchiveState;
        }
        if let worth_store::Error::ArchiveLimit { required } = error {
            return Self::ArchiveLimit { required };
        }
        if let worth_store::Error::OutsideCoverage = error {
            return Self::OutsideCoverage;
        }
        if let worth_store::Error::BackupIndeterminate { id } = error {
            return Self::BackupIndeterminate { id: Box::new(id) };
        }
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
