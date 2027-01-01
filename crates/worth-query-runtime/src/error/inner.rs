//! Internal refusal representation owned exclusively by `worth-query-runtime`.

use worth_id::{BranchId, CommitId, EntityId};

use super::{
    AnswerRefusal, CursorRefusal, EmissionOwner, Error, FormulaFault, IdempotencyUnknownReason,
    RefusedProducer, Violation,
};

/// Exhaustive internal error variants behind opaque [`Error`].
#[derive(Clone, Debug)]
pub enum ErrorInner {
    ReachIncomplete {
        reach: &'static str,
        limit: worth_relational::TraversalLimit,
    },
    UnlawfulSummary {
        reduction: &'static str,
        law: &'static str,
    },
    Declaration(Box<worth_query_decl::Error>),
    Relational(Box<worth_relational::Error>),
    Store(Box<worth_store::Error>),
    SpeculativeBranches,
    SpeculativeCut {
        point: Box<worth_store::RecoveryPoint>,
        gesture: Option<BranchId>,
    },
    RevokedLater(Box<worth_home::PrefixReport>),
    Authz(Box<worth_authz::Error>),
    Exec(worth_exec::Error),
    DemandStopped(worth_exec::ExecutionStop),
    Write(super::WriteViolation),
    Unsupported {
        item: &'static str,
        why: &'static str,
    },
    Undeclared {
        name: &'static str,
    },
    NotFound(EntityId),
    Frozen {
        owner: EntityId,
    },
    Cursor(CursorRefusal),
    Invariant(Violation),
    UnresolvedConflicts(Vec<String>),
    HeadMoved {
        branch: BranchId,
        heads: Option<Box<(worth_relational::BranchHead, worth_relational::BranchHead)>>,
    },
    AccessDenied {
        record: &'static str,
    },
    UnconfinedRead,
    LeaseChanged,
    ForeignView,
    Contended {
        attempts: u8,
    },
    ReleaseUnavailable,
    Indeterminate,
    IdempotencyConflict,
    InFlight,
    UnknownBookmark,
    BranchName {
        exists: bool,
    },
    StepUpRequired(EntityId, Option<worth_authz::IntentDigest>),
    Withheld {
        field: &'static str,
    },
    SpeculativeBranch {
        branch: BranchId,
    },
    NoMergeContribution,
    SpeculativeEffect {
        action: &'static str,
    },
    BatchItem {
        index: usize,
        source: Error,
    },
    SnapshotStale {
        commit: CommitId,
    },
    ProducerUnregistered {
        producer: &'static str,
    },
    ProducerOrder {
        problem: worth_relational::OrderProblem,
        path: Box<[worth_relational::DependencyStep]>,
    },
    EmissionOwner(Box<EmissionOwner>),
    Schema {
        producer: &'static str,
        root: &'static str,
    },
    CyclicProducerDependency,
    QuestionTooLarge,
    RecipeBinding {
        reason: super::RecipeBinding,
        recipe: &'static str,
    },
    QuestionDeclined {
        recipe: &'static str,
    },
    ProducerRefused(Box<RefusedProducer>),
    ProducerDefect {
        producer: &'static str,
        subject: EntityId,
        defect: worth_relational::ProducerDefect,
    },
    DerivedField {
        row: &'static str,
        field: &'static str,
        cause: worth_query_decl::lowering::FormulaCause,
    },
    IdempotencyUnknown {
        reason: IdempotencyUnknownReason,
    },
    Formula(FormulaFault),
    OutsideFootprint {
        reading: &'static str,
        row: &'static str,
        reduction: Option<&'static str>,
    },
    UndeclaredEffect,
    ObservationUnavailable,
    InvalidReport,
    ObservationCapacity,
    ScheduleFailures(Vec<(EntityId, Error)>),
    EffectHandler {
        reason: Box<str>,
    },
    UnbornQuestionSubject(EntityId),
    AnswerClosed(EntityId),
    AnswerRefused(Box<AnswerRefusal>),
    LiveClosed,
}
