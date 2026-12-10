//! The one refusal type of the front door. Every dependency's refusal is
//! boxed, so a `Result<_, Error>` stays small on every hot path.

use std::fmt;

use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::HolderCensus;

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
    /// The home is closing or closed.
    HomeClosed,
    /// Live holders keep the home from closing.
    HoldersRemain(Box<HolderCensus>),
    /// A pagination cursor was refused.
    Cursor(CursorRefusal),
    /// A declared invariant refused the batch.
    Invariant {
        rule: &'static str,
        message: Box<str>,
    },
    /// The batch kept losing the race for its branch head.
    Contended {
        attempts: u8,
    },
    /// The commit is not one this home recorded on the branch.
    UnknownCommit(CommitId),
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
    /// The action wrote rows of `wrote`, which it does not declare.
    UndeclaredWrite {
        action: &'static str,
        wrote: &'static str,
    },
    /// An internal lock was poisoned by a panic; reopen the home.
    Poisoned,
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
            Self::HomeClosed => f.write_str("the home is closing; it admits no new session, snapshot, gesture or commit"),
            Self::HoldersRemain(census) => write!(f, "the home still has live holders ({census:?}); drop or adopt them, then close again"),
            Self::Cursor(refusal) => write!(f, "pagination cursor refused ({refusal:?}); restart the query from its first page"),
            Self::Invariant { rule, message } => write!(f, "invariant `{rule}` refused the batch: {message}"),
            Self::Contended { attempts } => write!(f, "the branch head moved under the batch {attempts} times; retry later"),
            Self::UnknownCommit(commit) => write!(f, "commit {commit} carries no host record on this branch's history"),
            Self::UnknownBookmark => f.write_str("no bookmark has that name; list them with SessionUndo::bookmarks"),
            Self::BranchName { exists: true } => f.write_str("a branch already has that name; pick another"),
            Self::BranchName { exists: false } => f.write_str("no branch has that name; list them with SessionBranches::list"),
            Self::StepUpRequired(entity) => write!(f, "{entity} needs a fresh step-up proof from the home's trusted issuer"),
            Self::Withheld { field } => write!(f, "field `{field}` is not disclosed to this reader; read the row with ReadAccess::read"),
            Self::GestureOpen(branch) => write!(f, "branch {} is an open gesture; adopt or cancel it first", branch.get()),
            Self::SpeculativeEffect { action } => write!(f, "action `{action}` sends an external effect; run it on a durable branch, not a memory-only branch or an unadopted gesture"),
            Self::UndeclaredWrite { action, wrote } => write!(f, "action `{action}` wrote `{wrote}`, which its `writes` does not declare"),
            Self::Poisoned => f.write_str("a home lock was poisoned by a panic; reopen the home"),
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
            | Self::HomeClosed
            | Self::HoldersRemain(_)
            | Self::Cursor(_)
            | Self::Invariant { .. }
            | Self::Contended { .. }
            | Self::UnknownCommit(_)
            | Self::UnknownBookmark
            | Self::BranchName { .. }
            | Self::StepUpRequired(_)
            | Self::Withheld { .. }
            | Self::GestureOpen(_)
            | Self::SpeculativeEffect { .. }
            | Self::UndeclaredWrite { .. }
            | Self::Poisoned => None,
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
            Rel::HomeClosed => Self::HomeClosed,
            Rel::HoldersRemain(census) => Self::HoldersRemain(Box::new(census)),
            Rel::UnknownEntity(entity) => Self::NotFound(entity),
            Rel::Poisoned => Self::Poisoned,
            // One refusal shape for every authority decision, whichever
            // layer made it.
            Rel::Authz(refusal) => Self::Authz(Box::new(refusal)),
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
            | Rel::StillReferencedByBranches { .. }
            | Rel::Conflict(_)
            | Rel::HeadMoved { .. }
            | Rel::TagMoved
            | Rel::NothingToUndo
            | Rel::NothingToRedo
            | Rel::EffectAlreadySent { .. }
            | Rel::StaleClaim { .. }
            | Rel::EffectState { .. }
            | Rel::ForeignView
            | Rel::EffectPinMismatch { .. }
            | Rel::GestureActive(_)
            | Rel::NotAGesture(_)
            | Rel::MainBranch
            | Rel::MergeConflicts { .. }
            | Rel::MergePlanChanged
            | Rel::Stage { .. }
            | Rel::Naming(_)
            | Rel::DuplicateBirth { .. }
            | Rel::LineagePostureMismatch { .. }
            | Rel::InvalidMergeKeeper { .. }
            | Rel::UnknownName(_)
            | Rel::DanglingReference { .. }
            | Rel::Corrupt(_)
            | Rel::Producer(_)
            | Rel::ExpectationFailed { .. }
            | Rel::EffectPosture { .. }) => Self::Relational(Box::new(other)),
        }
    }
}

impl From<worth_query_decl::Error> for Error {
    fn from(error: worth_query_decl::Error) -> Self {
        Self::Declaration(Box::new(error))
    }
}

impl From<worth_value::Error> for Error {
    fn from(error: worth_value::Error) -> Self {
        Self::Declaration(Box::new(worth_query_decl::Error::Value(error)))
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
        Self::Poisoned
    }
}
