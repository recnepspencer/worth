//! The one refusal type of the front door. Every dependency's refusal is
//! boxed, so a `Result<_, Error>` stays small on every hot path.

mod kind;
mod spec;
mod unknown;

use std::fmt;

use worth_id::{BranchId, CommitId, EntityId};

pub(crate) use unknown::Unknown;
pub use worth_id::RefusalKind;

/// Why a cursor handed back to the home was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorRefusal {
    /// The bytes are not a cursor this home's encoding produces.
    Malformed,
    /// The authentication tag does not match: the cursor was forged or
    /// altered after it was issued.
    Forged,
    /// The cursor was issued for another home, branch, query, parameters,
    /// filter or order.
    Foreign,
}

/// Why a front-door operation refused.
#[derive(Debug)]
pub enum Error {
    /// The program's declarations refused, or a typed value did not decode.
    Declaration(Box<worth_query_decl::Error>),
    /// The relational spine refused.
    Relational(Box<worth_relational::Error>),
    Store(Box<worth_store::Error>),
    Authz(Box<worth_authz::Error>),
    /// Work stopped: cancelled, timed out or over budget.
    Exec(worth_exec::Error),
    /// The program declares something this front door cannot lower yet.
    Unsupported {
        item: &'static str,
        why: &'static str,
    },
    /// `name` is not declared by the program.
    Undeclared {
        name: &'static str,
    },
    /// The entity does not exist on the read branch, or the reader may not
    /// see it; the two are never told apart.
    NotFound(EntityId),
    /// A pagination cursor was refused.
    Cursor(CursorRefusal),
    /// A declared invariant refused the write.
    Invariant {
        rule: &'static str,
        message: Box<str>,
    },
    /// The branch no longer matches the supplied head token.
    HeadMoved {
        branch: BranchId,
    },
    /// The lease generation or expiry no longer admits this operation.
    LeaseChanged,
    /// Snapshots differ in home, principal or purpose.
    ForeignView,
    /// The write kept losing the race for its branch head.
    Contended {
        attempts: u8,
    },
    /// A keyed write ran nothing on this call: it was replayed, is in
    /// flight elsewhere, or its key conflicts.
    NotExecuted {
        outcome: &'static str,
    },
    /// The operation needs a named bookmark that does not exist.
    UnknownBookmark,
    /// A branch name is taken, or names no branch.
    BranchName {
        exists: bool,
    },
    /// The step-up proof is missing, stale, spent or untrusted, or the
    /// home installed no fresh-authentication policy.
    StepUpRequired(EntityId),
    /// A required field of the row is withheld or redacted from the
    /// reader; read it field by field instead.
    Withheld {
        field: &'static str,
    },
    /// The branch is a workspace gesture; adopt or cancel it first.
    GestureOpen(BranchId),
    /// An action with an external effect may not run on a speculative
    /// branch (memory-only, or a gesture before it is adopted).
    SpeculativeEffect {
        action: &'static str,
    },
    /// The action exceeded its declared row or field permissions on `wrote`.
    UndeclaredWrite {
        action: &'static str,
        wrote: &'static str,
    },
    /// The principal's authority changed since the snapshot was pinned,
    /// and its commit can no longer be disclosed under the authority now
    /// standing (rewound out of its branch, or its branch deleted).
    SnapshotStale {
        commit: CommitId,
    },
    /// The program declares a required producer the home was not given an
    /// implementation of; register it with `HomeBuilder::produce`.
    ProducerUnregistered {
        producer: &'static str,
    },
    /// A required producer refused the inputs a commit gave it, so the
    /// whole commit, with every output coupled to it, was refused.
    ProducerRefused {
        reason: Box<str>,
    },
    /// No receipt answers a keyed run's key, and the key was issued before
    /// the retention watermark: a retired receipt may have, so the run is
    /// neither replayed nor run again.
    IdempotencyUnknown {
        reason: IdempotencyUnknownReason,
    },
    /// A formula written to field `field` of a row of `entity` does not
    /// admit: a syntax or type error, an unknown or out-of-scope field, a
    /// field disclosed more strictly than the formula, or a cycle. `span`
    /// is the `[start, end)` byte span of the source at fault, when one
    /// part of it is. The branch is left as it was.
    Formula {
        entity: &'static str,
        field: &'static str,
        span: Option<(u32, u32)>,
        reason: Box<str>,
    },
    /// A memoized reading read `row`, outside the footprint it declared.
    OutsideFootprint {
        reading: &'static str,
        row: &'static str,
    },
    /// A batch sent an external effect without running an action whose
    /// declared effect posture is external.
    UndeclaredEffect,
    /// A required observation is absent, stale or replaced.
    ObservationUnavailable,
    /// A report has an invalid sequence, conflicts with its predecessor
    /// or cannot have a representable deadline.
    InvalidReport,
    /// This channel has reached its declared subject capacity.
    ObservationCapacity,
    /// The live handle was closed; open a new one.
    LiveClosed,
}

/// Why a keyed run's outcome cannot be told.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdempotencyUnknownReason {
    /// The key was issued before the retention watermark, and no receipt
    /// answers it: a retired one may have.
    RetentionExpired,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Declaration(e) => write!(f, "declaration: {e}"),
            Self::Relational(e) => write!(f, "{e}"),
            Self::Store(e) => write!(f, "store: {e}"),
            Self::Authz(e) => write!(f, "authorization: {e}"),
            Self::Exec(e) => write!(f, "execution stopped: {e}"),
            Self::Unsupported { item, why } => write!(f, "`{item}` cannot open: {why}"),
            Self::Undeclared { name } => write!(f, "`{name}` is not declared by the program; add it to worth_program!"),
            Self::NotFound(entity) => write!(f, "{entity} does not exist on this branch or is not visible to this principal"),
            Self::Cursor(refusal) => write!(f, "pagination cursor refused ({refusal:?}); restart the query from its first page"),
            Self::Invariant { rule, message } => write!(f, "invariant `{rule}` refused the write: {message}"),
            Self::HeadMoved { branch } => worth_relational::Error::HeadMoved { branch: *branch }.fmt(f),
            Self::LeaseChanged => worth_relational::Error::LeaseChanged.fmt(f),
            Self::ForeignView => worth_relational::Error::ForeignView.fmt(f),
            Self::Contended { attempts } => write!(f, "the branch head moved under the write {attempts} times; retry later"),
            Self::NotExecuted { outcome } => write!(f, "the keyed write ran nothing on this call ({outcome}); match on Acted to read the outcome"),
            Self::UnknownBookmark => f.write_str("no bookmark has that name; list them with SessionUndo::bookmarks"),
            Self::BranchName { exists: true } => f.write_str("a branch already has that name; pick another"),
            Self::BranchName { exists: false } => f.write_str("no branch has that name; list them with SessionBranches::list"),
            Self::StepUpRequired(entity) => write!(f, "{entity} needs a fresh step-up proof from the home's trusted issuer"),
            Self::Withheld { field } => write!(f, "field `{field}` is not disclosed to this reader; read the row through its view with PinnedSnapshot::view"),
            Self::GestureOpen(branch) => write!(f, "branch {} is an open gesture; adopt or cancel it first", branch.get()),
            Self::SpeculativeEffect { action } => write!(f, "action `{action}` sends an external effect; run it on a durable branch, not a memory-only branch or an unadopted gesture"),
            Self::UndeclaredWrite { action, wrote } => write!(f, "action `{action}` exceeded its declared writes on `{wrote}`"),
            Self::SnapshotStale { commit } => write!(f, "authority changed since commit {commit} was pinned, and it can no longer be disclosed; pin the branch again"),
            Self::ProducerUnregistered { producer } => write!(f, "required producer `{producer}` has no implementation; register it with HomeBuilder::produce"),
            Self::IdempotencyUnknown { reason } => write!(f, "the keyed run's outcome is unknown ({reason:?}): its key predates the retention watermark and no receipt answers it; reconcile out of band, never retry blindly"),
            Self::ProducerRefused { reason } => write!(f, "a required producer refused the commit: {reason}"),
            Self::Formula { entity, field, span: Some((start, end)), reason } => write!(f, "the formula written to `{entity}.{field}` does not admit at bytes {start}..{end}: {reason}"),
            Self::Formula { entity, field, span: None, reason } => write!(f, "the formula written to `{entity}.{field}` does not admit: {reason}"),
            Self::OutsideFootprint { reading, row } => write!(f, "reading `{reading}` read `{row}`, outside its declared footprint; declare it in the reading's Footprint"),
            Self::UndeclaredEffect => f.write_str("a write sent an external effect from an action that does not declare `effect = external`"),
            Self::ObservationUnavailable => f.write_str("a required observation is unavailable"),
            Self::InvalidReport => f.write_str("invalid observation sequence or deadline"),
            Self::ObservationCapacity => f.write_str("observation channel at capacity"),
            Self::LiveClosed => f.write_str("the live handle is closed; open another with Session::live or Session::changes"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// The execution stop this refusal is, apart from any domain refusal.
    pub fn stop(&self) -> Option<worth_exec::ExecutionStop> {
        match self {
            Self::Exec(error) => Some(error.stop()),
            Self::Relational(error) => error.stop(),
            Self::Declaration(_)
            | Self::Store(_)
            | Self::Authz(_)
            | Self::Unsupported { .. }
            | Self::Undeclared { .. }
            | Self::NotFound(_)
            | Self::Cursor(_)
            | Self::Invariant { .. }
            | Self::HeadMoved { .. }
            | Self::LeaseChanged
            | Self::ForeignView
            | Self::Contended { .. }
            | Self::NotExecuted { .. }
            | Self::UnknownBookmark
            | Self::BranchName { .. }
            | Self::StepUpRequired(_)
            | Self::Withheld { .. }
            | Self::GestureOpen(_)
            | Self::SpeculativeEffect { .. }
            | Self::UndeclaredWrite { .. }
            | Self::SnapshotStale { .. }
            | Self::ProducerUnregistered { .. }
            | Self::ProducerRefused { .. }
            | Self::IdempotencyUnknown { .. }
            | Self::Formula { .. }
            | Self::OutsideFootprint { .. }
            | Self::UndeclaredEffect
            | Self::ObservationUnavailable
            | Self::InvalidReport
            | Self::ObservationCapacity
            | Self::LiveClosed => None,
        }
    }

    pub(crate) fn unsupported(item: &'static str, why: &'static str) -> Self {
        Self::Unsupported { item, why }
    }
}

impl From<worth_relational::Error> for Error {
    fn from(error: worth_relational::Error) -> Self {
        use worth_relational::Error as Rel;
        match error {
            Rel::Store(error @ worth_store::Error::LeaseMissing { .. }) => Self::from(error),
            Rel::Conflict(worth_relational::ConflictReason::ObservationUnavailable) => {
                Self::ObservationUnavailable
            }
            Rel::HeadMoved { branch } => Self::HeadMoved { branch },
            Rel::InvalidInitialOwner(why) => Self::unsupported("initial_owner", why),
            Rel::LeaseChanged => Self::LeaseChanged,
            Rel::ForeignView => Self::ForeignView,
            Rel::UnknownEntity(entity) => Self::NotFound(entity),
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
            | Rel::TagMoved
            | Rel::NothingToUndo
            | Rel::NothingToRedo
            | Rel::EffectAlreadySent { .. }
            | Rel::StaleClaim { .. }
            | Rel::EffectState { .. }
            | Rel::EffectPinMismatch { .. }
            | Rel::GestureActive(_)
            | Rel::NotAGesture(_)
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
            | worth_query_decl::Error::InvalidPlanDigest
            | worth_query_decl::Error::InvalidName { .. }
            | worth_query_decl::Error::DuplicateName { .. }
            | worth_query_decl::Error::Undeclared { .. }
            | worth_query_decl::Error::TableCollision { .. }
            | worth_query_decl::Error::InvalidDeclaration { .. }
            | worth_query_decl::Error::FieldKind { .. }
            | worth_query_decl::Error::MissingField { .. }
            | worth_query_decl::Error::WrongTable { .. }
            | worth_query_decl::Error::QueryRequiresIndex { .. }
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
