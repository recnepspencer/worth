//! What kind of refusal an [`Error`] is, for a consumer to act on without
//! reading its text. The kind is a function of the refusal alone and only
//! ever coarsens it: it tells the caller nothing the refusal did not, so a
//! row withheld from the principal and a row that never existed are the
//! same kind ([`RefusalKind::NotFound`]), and a gate is named by its
//! identity only, never by the reasons it read. Every match is exhaustive,
//! so a new refusal of any layer is classified where it is added.

use worth_authz::GateId;
use worth_relational::Error as Rel;

use super::Error;

/// The kind of a front-door refusal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RefusalKind {
    /// The principal lacks a right, a fresh step-up proof, or sight of a
    /// field the operation needs.
    Authz,
    /// The branch's protection, or its effect posture, forbids the
    /// operation outright, whoever asks.
    Protection,
    /// A merge's approval quorum is unmet, or an approval cannot count.
    Approval,
    /// The gate of the target branch's policy refused the movement;
    /// compare it with the declared gate's id. Its reasons may read rows
    /// the principal may not see, so none is told.
    Gate(GateId),
    /// Another writer, merge or run got there first, a merge left
    /// conflicts unresolved, or a name or key is taken.
    Conflict,
    /// What the caller planned against moved: a merge plan, a branch
    /// head, a pinned snapshot or a stated precondition. Read it again.
    Stale,
    /// A relation's declared law, or a reference a write would leave
    /// dangling.
    GraphLaw,
    /// No such entity, branch, commit, bookmark, name or artifact, or one
    /// the principal may not see: the two are never told apart.
    NotFound,
    /// The request is invalid as given: a declared invariant, a value, a
    /// shape, a cursor, a declaration or an undeclared write.
    Validation,
    /// The work stopped (cancelled, timed out or over budget), or the
    /// home or the handle is closing or closed.
    Unavailable,
    /// The home, its storage or its configuration failed; reopen or
    /// restore it.
    Internal,
}

impl Error {
    /// What kind of refusal this is.
    pub fn kind(&self) -> RefusalKind {
        use RefusalKind as K;
        match self {
            Self::Relational(error) => relational(error),
            Self::Store(error) => store(error),
            Self::Authz(error) => authz(error),
            Self::Exec(_) | Self::LiveClosed => K::Unavailable,
            Self::NotFound(_) | Self::UnknownBookmark | Self::BranchName { exists: false } => {
                K::NotFound
            }
            Self::StepUpRequired(_) | Self::Withheld { .. } => K::Authz,
            Self::Contended { .. }
            | Self::NotExecuted { .. }
            | Self::BranchName { exists: true }
            | Self::GestureOpen(_)
            | Self::IdempotencyUnknown { .. } => K::Conflict,
            Self::SnapshotStale { .. } => K::Stale,
            Self::ProducerUnregistered { .. } => K::Internal,
            Self::Declaration(_)
            | Self::Unsupported { .. }
            | Self::Undeclared { .. }
            | Self::Cursor(_)
            | Self::Invariant { .. }
            | Self::SpeculativeEffect { .. }
            | Self::UndeclaredWrite { .. }
            | Self::ProducerRefused { .. }
            | Self::OutsideFootprint { .. }
            | Self::UndeclaredEffect => K::Validation,
        }
    }
}

fn relational(error: &Rel) -> RefusalKind {
    use RefusalKind as K;
    match error {
        Rel::Authz(error) => authz(error),
        Rel::Store(error) => store(error),
        Rel::Merge(error) => merge(*error),
        Rel::Stage { cause, .. } => relational(cause),
        Rel::GateRefused { gate } => K::Gate(*gate),
        Rel::UnknownBranch(_)
        | Rel::UnknownCommit(_)
        | Rel::UnknownEntity(_)
        | Rel::UnknownEffect(_)
        | Rel::UnknownName(_) => K::NotFound,
        Rel::Law { .. }
        | Rel::DanglingReference { .. }
        | Rel::IdentifiedEdge { .. }
        | Rel::StillReferencedByBranches { .. } => K::GraphLaw,
        Rel::MainBranch | Rel::EffectDispatchHeld { .. } => K::Protection,
        Rel::HeadMoved { .. }
        | Rel::TagMoved
        | Rel::MergePlanChanged
        | Rel::ExpectationFailed { .. }
        | Rel::BranchNeedsReconciliation { .. } => K::Stale,
        Rel::Conflict(_)
        | Rel::NothingToUndo
        | Rel::NothingToRedo
        | Rel::EffectAlreadySent { .. }
        | Rel::StaleClaim { .. }
        | Rel::EffectState { .. }
        | Rel::GestureActive(_)
        | Rel::MergeConflicts { .. }
        | Rel::DuplicateBirth { .. }
        | Rel::HoldersRemain(_)
        | Rel::ExternalEffectCannotRewind { .. } => K::Conflict,
        Rel::Exec(_) | Rel::HomeClosed => K::Unavailable,
        Rel::Id(_) | Rel::Signal(_) | Rel::Corrupt(_) | Rel::CorruptBlob { .. } | Rel::Poisoned => {
            K::Internal
        }
        Rel::Value(_)
        | Rel::Ptree(_)
        | Rel::UnknownTable(_)
        | Rel::UnknownAspect(_)
        | Rel::UnknownRelation(_)
        | Rel::UnknownAction(_)
        | Rel::UnknownBranchPolicy(_)
        | Rel::WrongTable { .. }
        | Rel::Shape { .. }
        | Rel::ReservedCluster(_)
        | Rel::Schema(_)
        | Rel::OneOf { .. }
        | Rel::Invariant { .. }
        | Rel::RuleViolated { .. }
        | Rel::ForeignView
        | Rel::EffectPinMismatch { .. }
        | Rel::NotAGesture(_)
        | Rel::Naming(_)
        | Rel::LineagePostureMismatch { .. }
        | Rel::InvalidMergeKeeper { .. }
        | Rel::Producer(_)
        | Rel::EffectPosture { .. }
        | Rel::BreakGlass(_)
        | Rel::EnvironmentForkSharesHome { .. } => K::Validation,
    }
}

fn authz(error: &worth_authz::Error) -> RefusalKind {
    use worth_authz::Error as Authz;
    use RefusalKind as K;
    match error {
        Authz::PrincipalInactive { .. }
        | Authz::MissingRight { .. }
        | Authz::RowsOutOfReach { .. }
        | Authz::DelegationBroken { .. }
        | Authz::FreshAuthRefused { .. } => K::Authz,
        Authz::DirectWriteForbidden { .. }
        | Authz::DeleteForbidden { .. }
        | Authz::MergeAsSourceForbidden { .. }
        | Authz::MergeIntoForbidden { .. }
        | Authz::BranchFromForbidden { .. } => K::Protection,
        Authz::ApproverRequired { .. }
        | Authz::ActorNotDistinct { .. }
        | Authz::RecordedActorMissing { .. }
        | Authz::QuorumUnmet { .. }
        | Authz::AuthorsUnknown { .. }
        | Authz::ApproverRepeated { .. } => K::Approval,
        Authz::TraversalBudgetExceeded { .. } => K::Unavailable,
        Authz::UnknownEdge { .. } | Authz::EdgeOverflow { .. } | Authz::AudienceMismatch { .. } => {
            K::Internal
        }
        Authz::FieldCountMismatch { .. }
        | Authz::UnsealedSecretField { .. }
        | Authz::SecretOutsideSecretField { .. }
        | Authz::SecretFieldNotIndexable
        | Authz::FilterNotBoolean
        | Authz::FilterOperandUnbound { .. }
        | Authz::FilterOperandKind { .. }
        | Authz::Expression(_)
        | Authz::NotSummable { .. }
        | Authz::AggregateOverflow { .. }
        | Authz::CursorOrderMismatch
        | Authz::ZeroLimit => K::Validation,
        Authz::CorpusStore(never) => match *never {},
    }
}

fn merge(error: worth_merge::Error) -> RefusalKind {
    use worth_merge::Error as Merge;
    use RefusalKind as K;
    match error {
        Merge::WalkBudgetExhausted => K::Unavailable,
        Merge::HistoryUnavailable { .. } => K::Internal,
        Merge::EmptyIntersection => K::NotFound,
        Merge::CounterOutOfRange
        | Merge::ForeignCounterEvents
        | Merge::UnionOnlyRemoval { .. }
        | Merge::DuplicatePlanSubject
        | Merge::MalformedPlanDigest => K::Validation,
    }
}

fn store(error: &worth_store::Error) -> RefusalKind {
    use worth_store::Error as Store;
    use RefusalKind as K;
    match error {
        Store::NotFound { .. } | Store::BlobMissing { .. } | Store::LeaseMissing { .. } => {
            K::NotFound
        }
        Store::WriterLocked => K::Conflict,
        Store::BudgetExceeded { .. }
        | Store::CacheSaturated { .. }
        | Store::PinRefused { .. }
        | Store::FullSyncUnavailable { .. }
        | Store::Exhausted => K::Unavailable,
        Store::InvalidName { .. }
        | Store::InvalidConfig { .. }
        | Store::ForeignHome { .. }
        | Store::SeedOverHistory
        | Store::TooLarge { .. }
        | Store::SeekBeforeStart => K::Validation,
        Store::Media { .. }
        | Store::Crashed
        | Store::Corrupt { .. }
        | Store::StaleGeneration { .. }
        | Store::PageMissing { .. }
        | Store::ForeignCommit
        | Store::CheckpointAhead { .. }
        | Store::CheckpointBehind { .. }
        | Store::ChunkCorrupt { .. }
        | Store::Poisoned => K::Internal,
    }
}
