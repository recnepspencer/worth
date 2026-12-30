//! The one refusal type of the front door. Every dependency's refusal is
//! boxed, so a `Result<_, Error>` stays small on every hot path.

mod answer;
mod convert;
mod demanded;
mod kind;
mod refused;
mod spec;
mod unknown;

use std::fmt;

use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::Stop;

pub use answer::AnswerRefusal;
pub(crate) use unknown::Unknown;
pub use worth_id::RefusalKind;

pub use demanded::Demanded;
pub use kind::CursorRefusal;
pub use refused::RefusedProducer;

/// An emitted table's immediate owner differs from the producer's root.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct EmissionOwner {
    pub producer: &'static str,
    pub table: &'static str,
    pub root: &'static str,
    pub required: &'static str,
}

/// Why a front-door operation refused.
#[derive(Clone, Debug)]
pub enum Error {
    BrokenReference(crate::BrokenReference),
    ContestedKey {
        row: &'static str,
        subject: EntityId,
    },
    /// A bounded reach query could not close its visible frontier.
    ReachIncomplete {
        reach: &'static str,
        limit: crate::TraversalLimit,
    },
    UnlawfulSummary {
        reduction: &'static str,
        law: &'static str,
    },
    /// A disclosed group exceeds the exact measure representation.
    AggregateOverflow {
        index: &'static str,
    },
    /// The program's declarations refused, or a typed value did not decode.
    Declaration(Box<worth_query_decl::Error>),
    /// The relational spine refused.
    Relational(Box<worth_relational::Error>),
    Store(Box<worth_store::Error>),
    SpeculativeBranches,
    SpeculativeCut {
        point: Box<worth_store::RecoveryPoint>,
        gesture: Option<BranchId>,
    },
    /// The archive withdraws access after the point of a restore that had
    /// not decided on it ([`LaterAuthority`](crate::LaterAuthority)), or
    /// that asked to apply a withdrawal no row over the point can make.
    RevokedLater(Box<worth_home::PrefixReport>),
    Authz(Box<worth_authz::Error>),
    /// Work stopped: cancelled, timed out or over budget.
    Exec(worth_exec::Error),
    /// A stop ended a demand this caller passed on. The job or commit it
    /// ran under answers with the stop's own ceiling.
    DemandStopped(worth_exec::ExecutionStop),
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
    /// A frozen class admits only a separate state transition.
    Frozen {
        owner: EntityId,
    },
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
    /// A session asked for a record only the actions declaring it read.
    AccessDenied {
        record: &'static str,
    },
    /// A producer read a snapshot it was not handed, so nothing tracked it.
    UnconfinedRead,
    /// The lease generation or expiry no longer admits this operation.
    LeaseChanged,
    /// Snapshots differ in home, principal or purpose.
    ForeignView,
    /// The write kept losing the race for its branch head.
    Contended {
        attempts: u8,
    },
    /// Disclosure of the outcome is unavailable. Do not retry the action.
    ReleaseUnavailable,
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
    /// A memory-only fork or gesture cannot supply a durable head.
    SpeculativeBranch {
        branch: BranchId,
    },
    /// External effects require a durable branch.
    NoMergeContribution,
    SpeculativeEffect {
        action: &'static str,
    },
    /// The action exceeded its declared row or field permissions on `wrote`.
    UndeclaredWrite {
        action: &'static str,
        wrote: &'static str,
    },
    /// The selected commit can no longer be fenced under current authority,
    /// or the operation requires class continuity the pin cannot establish.
    SnapshotStale {
        commit: CommitId,
    },
    /// The program declares a required producer the home was not given an
    /// implementation of; register it with `HomeBuilder::produce`.
    ProducerUnregistered {
        producer: &'static str,
    },
    /// The declared inputs of ranked producers contain a cycle.
    ProducerOrder {
        problem: crate::OrderProblem,
        path: Box<[crate::DependencyStep]>,
    },
    /// An emitted child belongs directly to the producer's disclosure root.
    EmissionOwner(Box<EmissionOwner>),
    /// The ranked producer lacks its required scheduling projection.
    Schema {
        producer: &'static str,
        root: &'static str,
    },
    /// A memoized producer demanded an ancestor of its own computation.
    CyclicProducerDependency,
    /// The canonical encoding of a question exceeds 4096 bytes.
    QuestionTooLarge,
    /// A declared question has no implementation, or has two; register it
    /// once with `HomeBuilder::recipe`.
    RecipeBinding {
        recipe: &'static str,
    },
    /// The recipe declined a question whose caller can only take an answer.
    QuestionDeclined {
        recipe: &'static str,
    },
    /// A required producer refused the inputs a commit gave it, so the
    /// whole commit was refused. [`RefusedProducer::of`] opens the evidence.
    ProducerRefused(Box<RefusedProducer>),
    /// A producer broke its declaration or the platform's contract, which no
    /// change of the batch answers. `producer` is the row for a field the
    /// platform derives.
    ProducerDefect {
        producer: &'static str,
        subject: EntityId,
        defect: crate::ProducerDefect,
    },
    /// The formula of a derived field has no value over the committed row.
    DerivedField {
        row: &'static str,
        field: &'static str,
        cause: worth_query_decl::FormulaCause,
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
        /// The declared reduction blocked by a field-only memo ceiling.
        reduction: Option<&'static str>,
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
    /// Failures in firing order, ending at the first fatal failure.
    /// Worker callbacks receive one entry at a time.
    ScheduleFailures(Vec<(EntityId, Error)>),
    /// An effect dispatch or reconciliation handler returned an error.
    EffectHandler {
        reason: Box<str>,
    },
    /// The question behind this answer row no longer stands, or its value
    /// was already supplied. A reader who may not see the row is told
    /// [`Self::NotFound`] instead.
    AnswerClosed(EntityId),
    /// The answer's installed check refused the supplied value.
    AnswerRefused(Box<AnswerRefusal>),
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
            Self::SpeculativeCut { point, gesture: Some(branch) } => write!(f, "active gesture on {branch:?} at recovery point {point:?}"),
            Self::RevokedLater(found) => write!(f, "the archive revokes access after recovery point {:?}: {:?}", found.point, found.later_revocations),
            Self::SpeculativeCut { point, gesture: None } => write!(f, "memory-only branch at recovery point {point:?}"),
            Self::SpeculativeBranches => worth_relational::Error::SpeculativeBranches.fmt(f),
            Self::Authz(e) => write!(f, "authorization: {e}"),
            Self::Exec(e) => write!(f, "execution stopped: {e}"),
            Self::DemandStopped(stop) => write!(f, "execution stopped: {stop:?}"),
            Self::Unsupported { item, why } => write!(f, "`{item}` cannot open: {why}"),
            Self::Undeclared { name } => write!(f, "`{name}` is not declared by the program; add it to worth_program!"),
            Self::Frozen { owner } => worth_relational::Error::Frozen { owner: *owner }.fmt(f),
            Self::NotFound(entity) => write!(f, "{entity} does not exist on this branch or is not visible to this principal"),
            Self::Cursor(refusal) => write!(f, "pagination cursor refused ({refusal:?}); restart the query from its first page"),
            Self::Invariant { rule, message } => write!(f, "invariant `{rule}` refused the write: {message}"),
            Self::HeadMoved { branch } => worth_relational::Error::HeadMoved { branch: *branch }.fmt(f),
            Self::AccessDenied { record } => write!(f, "`{record}` is owned by the actions that declare it; read it in one of them"),
            Self::UnconfinedRead => f.write_str("untracked PinnedSnapshot read in producer: use Confined or ProducerReads"),
            Self::LeaseChanged => worth_relational::Error::LeaseChanged.fmt(f),
            Self::AnswerClosed(row) => write!(f, "{row} no longer waits for this answer; ask the question again"),
            Self::AnswerRefused(refusal) => refusal.fmt(f),
            Self::ForeignView => worth_relational::Error::ForeignView.fmt(f),
            Self::Contended { attempts } => write!(f, "the branch head moved under the write {attempts} times; retry later"),
            Self::ReleaseUnavailable => f.write_str("release unavailable"),
            Self::NotExecuted { outcome } => write!(f, "the keyed write ran nothing on this call ({outcome}); match on Acted to read the outcome"),
            Self::UnknownBookmark => f.write_str("no bookmark has that name; list them with SessionUndo::bookmarks"),
            Self::BranchName { exists: true } => f.write_str("a branch already has that name; pick another"),
            Self::BranchName { exists: false } => f.write_str("no branch has that name; list them with SessionBranches::list"),
            Self::StepUpRequired(entity) => write!(f, "{entity} needs a fresh step-up proof from the home's trusted issuer"),
            Self::Withheld { field } => write!(f, "field `{field}` is not disclosed to this reader; read the row through its view with PinnedSnapshot::view"),
            Self::GestureOpen(branch) => write!(f, "branch {} is an open gesture; adopt or cancel it first", branch.get()),
            Self::SpeculativeBranch { branch } => write!(f, "branch {} is speculative; select a durable branch", branch.get()),
            Self::NoMergeContribution=>f.write_str("the target already contains this contribution"),
            Self::SpeculativeEffect { action } => write!(f, "action `{action}` sends an external effect; run it on a durable branch, not a memory-only branch or an unadopted gesture"),
            Self::UndeclaredWrite { action, wrote } => write!(f, "action `{action}` exceeded its declared writes on `{wrote}`"),
            Self::ReachIncomplete { reach, limit } => write!(f, "reach {reach} exhausted its {limit:?} bound"),
            Self::UnlawfulSummary {reduction,law}=>write!(f,"summary {reduction} violates {law}"),
            Self::AggregateOverflow{index}=>write!(f,"group total overflow for {index}"),
            Self::SnapshotStale { commit } => write!(f, "commit {commit} can no longer be disclosed on this basis; pin the branch again"),
            Self::ProducerUnregistered { producer } => write!(f, "required producer `{producer}` has no implementation; register it with HomeBuilder::produce"),
            Self::IdempotencyUnknown { reason } => write!(f, "the keyed run's outcome is unknown ({reason:?}): its key predates the retention watermark and no receipt answers it; reconcile out of band, never retry blindly"),
            Self::CyclicProducerDependency => f.write_str("cyclic memoized producer dependency"),
            Self::RecipeBinding { recipe } => write!(f, "question `{recipe}` needs exactly one implementation; register it once with HomeBuilder::recipe"),
            Self::QuestionDeclined { recipe } => write!(f, "recipe `{recipe}` declined the question"),
            Self::QuestionTooLarge => f.write_str("encoded question exceeds 4096 bytes"),
            Self::EmissionOwner(detail) => {
                let EmissionOwner {producer,table,root,required} = detail.as_ref();
                write!(f, "schema: producer `{producer}` emits `{table}` from class root `{root}`, but the row requires direct owner `{required}`")
            }
            Self::Schema {producer, root} => write!(f, "schema: ranked producer {producer} on root table {root} requires a registered footprint or an explicit global barrier"),
            Self::BrokenReference(b) => write!(f, "{}.{} on subject {}: {:?} reference", b.row, b.field, b.subject, b.breach),
            Self::ContestedKey { row, subject } => write!(f, "duplicate key for {row} on subject {subject}"),
            Self::ProducerOrder {problem, path} => write!(f, "producer order {problem:?}: {path:?}"),
            Self::ProducerRefused(refused) => write!(f, "required producer `{}` refused the commit over {}; read its reason with RefusedProducer::of", refused.producer(), refused.subject()),
            Self::ProducerDefect { producer, subject, defect } => write!(f, "producer `{producer}` broke its contract over {subject}: {defect:?}"),
            Self::DerivedField { row, field, cause } => write!(f, "the derived field `{row}.{field}` has no value: {cause}"),
            Self::Formula { entity, field, span: Some((start, end)), reason } => write!(f, "the formula written to `{entity}.{field}` does not admit at bytes {start}..{end}: {reason}"),
            Self::Formula { entity, field, span: None, reason } => write!(f, "the formula written to `{entity}.{field}` does not admit: {reason}"),
            Self::OutsideFootprint { reading, row, reduction: Some(source) } => write!(f, "reading `{reading}` requires reduction `{source}` on `{row}` outside its field-only memo footprint. Remove the field ceiling or ask a separate recipe for this reduction"),
            Self::OutsideFootprint { reading, row, reduction: None } => write!(f, "reading `{reading}` read `{row}`, outside its declared footprint; declare it in the reading's Footprint"),
            Self::UndeclaredEffect => f.write_str("a write sent an external effect from an action that does not declare `effect = external`"),
            Self::ObservationUnavailable => f.write_str("a required observation is unavailable"),
            Self::InvalidReport => f.write_str("invalid observation sequence or deadline"),
            Self::ObservationCapacity => f.write_str("observation channel at capacity"),
            Self::ScheduleFailures(failures) => {
                for (index, (id, cause)) in failures.iter().enumerate() {
                    if index != 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "schedule {id} failed: {cause}")?;
                }
                Ok(())
            }
            Self::EffectHandler { reason } => write!(f, "effect handler failed: {reason}"),
            Self::LiveClosed => f.write_str("the live handle is closed; open another with Session::live or Session::changes"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Declaration(error) = self {
            return Some(error.as_ref());
        }
        if let Self::Relational(error) = self {
            return Some(error.as_ref());
        }
        if let Self::Store(error) = self {
            return Some(error.as_ref());
        }
        if let Self::Authz(error) = self {
            return Some(error.as_ref());
        }
        if let Self::Exec(error) = self {
            return Some(error);
        }
        None
    }
}

impl Error {
    /// What interrupted the attempt before it had an answer, apart from any
    /// refusal: a request cancelled, timed out or over budget, or storage
    /// that could not be read.
    pub fn interruption(&self) -> Option<Stop> {
        if let Self::Exec(error) = self {
            return Some(Stop::Execution(error.stop()));
        }
        if let Self::DemandStopped(stop) = self {
            return Some(Stop::Execution(*stop));
        }
        if let Self::Relational(error) = self {
            return error.interruption();
        }
        matches!(self, Self::Store(_)).then_some(Stop::Storage)
    }

    pub(crate) fn unsupported(item: &'static str, why: &'static str) -> Self {
        Self::Unsupported { item, why }
    }
}
