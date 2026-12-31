//! The host's refusal facts. A wrapped relational, storage or
//! authorization refusal keeps its owner's row, so a refusal has one code
//! and one kind everywhere; only refusals the front door itself raises
//! have rows here.

use worth_id::{ErrorSpec, RefusalKind};

use super::Error;

const RETRY: bool = true;
const FINAL: bool = false;
const SAFE: bool = true;
/// The variant or its payload can reveal what the principal may not see.
const ORACLE: bool = false;

impl Error {
    /// Whether a fresh attempt can resolve this publication race.
    pub fn is_lost_race(&self) -> bool {
        if let Self::Relational(error) = self {
            return error.is_lost_race();
        }
        matches!(self, Self::HeadMoved { .. })
    }

    /// The stable facts of this refusal: its code, its kind, whether a
    /// retry can succeed, its S8 posture, its HTTP status and a fix hint.
    #[rustfmt::skip]
    pub fn spec(&self) -> ErrorSpec {
        use RefusalKind::{
            Authz, Conflict, Internal, NotFound, Stale, Unavailable, Validation,
        };
        match self {
            Self::Relational(error) => error.spec(),
            Self::Store(error) => error.spec(),
            Self::SpeculativeCut { .. } => ErrorSpec::new("HOST_SPECULATIVE_CUT", Validation, FINAL, ORACLE, 409, "Inspect this point offline or select a durable point explicitly."),
            Self::RevokedLater(_) => ErrorSpec::new("HOST_REVOKED_LATER", Validation, FINAL, ORACLE, 409, "Apply the later revocations with later_authority, or acknowledge the reported ones; any counted as inapplicable can only be acknowledged."),
            Self::SpeculativeBranches => worth_relational::Error::SpeculativeBranches.spec(),
            Self::Declaration(_) => ErrorSpec::new("HOST_DECLARATION", Validation, FINAL, SAFE, 422, "Fix the program declaration or the typed value it names."),
            Self::Authz(error) => error.spec(),
            Self::Exec(_) | Self::DemandStopped(_) => ErrorSpec::new("HOST_EXECUTION_STOPPED", Unavailable, FINAL, SAFE, 503, "Raise the work budget or deadline, or narrow the request."),
            Self::Unsupported { .. } => ErrorSpec::new("HOST_UNSUPPORTED", Validation, FINAL, SAFE, 501, "Drop or remodel the declaration the front door cannot lower."),
            Self::Undeclared { .. } => ErrorSpec::new("HOST_UNDECLARED", Validation, FINAL, SAFE, 404, "Add the declaration to worth_program!."),
            Self::Frozen { owner } => worth_relational::Error::Frozen { owner: *owner }.spec(),
            Self::NotFound(_) => ErrorSpec::new("HOST_NOT_FOUND", NotFound, FINAL, SAFE, 404, "Name an entity that exists and is visible on the branch."),
            Self::Cursor(_) => ErrorSpec::new("HOST_CURSOR", Validation, FINAL, SAFE, 400, "Restart the query from its first page."),
            Self::Invariant { .. } => ErrorSpec::new("HOST_INVARIANT", Validation, FINAL, ORACLE, 409, "Change the write so the declared invariant holds."),
            Self::HeadMoved { branch } => worth_relational::Error::HeadMoved { branch: *branch }.spec(),
            Self::AccessDenied { .. } => ErrorSpec::new("HOST_ACCESS_DENIED", Authz, FINAL, SAFE, 403, "Read the owned record in an action that declares it."),
            Self::UnconfinedRead => ErrorSpec::new("HOST_UNCONFINED_READ", Validation, FINAL, SAFE, 500, "Read rows through the Confined or ProducerReads the producer is handed."),
            Self::LeaseChanged => worth_relational::Error::LeaseChanged.spec(),
            Self::ForeignView => worth_relational::Error::ForeignView.spec(),
            Self::Contended { .. } => ErrorSpec::new("HOST_CONTENDED", Conflict, RETRY, SAFE, 409, "Retry the write later."),
            Self::ReleaseUnavailable => ErrorSpec::new("HOST_RELEASE_UNAVAILABLE", Unavailable, FINAL, SAFE, 403, ""),
            Self::NotExecuted { .. } => ErrorSpec::new("HOST_NOT_EXECUTED", Conflict, FINAL, SAFE, 409, "Match on Acted: the keyed run was replayed, is in flight or conflicts."),
            Self::UnknownBookmark => ErrorSpec::new("HOST_UNKNOWN_BOOKMARK", NotFound, FINAL, SAFE, 404, "List the bookmarks and name one of them."),
            Self::BranchName { exists: true } => ErrorSpec::new("HOST_BRANCH_NAME_TAKEN", Conflict, FINAL, ORACLE, 409, "Pick another branch name, or list the branches."),
            Self::BranchName { exists: false } => ErrorSpec::new("HOST_BRANCH_NAME_UNKNOWN", NotFound, FINAL, ORACLE, 404, "List the branches and name one of them."),
            Self::StepUpRequired(_) => ErrorSpec::new("HOST_STEP_UP_REQUIRED", Authz, FINAL, SAFE, 401, "Present a fresh step-up proof from the trusted issuer."),
            Self::Withheld { .. } => ErrorSpec::new("HOST_WITHHELD", Authz, FINAL, SAFE, 403, "Read the row through its view with PinnedSnapshot::view."),
            Self::GestureOpen(_) => ErrorSpec::new("HOST_GESTURE_OPEN", Conflict, FINAL, SAFE, 409, "Adopt or cancel the open gesture first."),
            Self::SpeculativeBranch { .. } => ErrorSpec::new("HOST_SPECULATIVE_BRANCH", Validation, FINAL, SAFE, 409, "Select a durable branch before acquiring its head."),
            Self::NoMergeContribution=> ErrorSpec::new("HOST_NO_MERGE_CONTRIBUTION", Validation, FINAL, false, 409, "Select a source with new work."),
            Self::SpeculativeEffect { .. } => ErrorSpec::new("HOST_SPECULATIVE_EFFECT", Validation, FINAL, SAFE, 409, "Run the effectful action on a durable branch."),
            Self::UndeclaredWrite { .. } => ErrorSpec::new("HOST_UNDECLARED_WRITE", Validation, FINAL, SAFE, 422, "Declare the written field or row in the action's `writes`."),
            Self::ReachIncomplete { reach, limit } => worth_relational::Error::ReachIncomplete {reach, limit: *limit}.spec(),
            Self::UnlawfulSummary {..}=>ErrorSpec::new("HOST_UNLAWFUL_SUMMARY",Internal,FINAL,ORACLE,500,"The declared summary failed its laws."),
            Self::AggregateOverflow {..} => ErrorSpec::new("HOST_AGGREGATE_OVERFLOW", Internal, FINAL, ORACLE, 500, "The group exceeded its exact range."),
            Self::SnapshotStale { .. } => ErrorSpec::new("HOST_SNAPSHOT_STALE", Stale, FINAL, SAFE, 409, "Pin the branch again to establish a current disclosure basis."),
            Self::ProducerUnregistered { .. } => ErrorSpec::new("HOST_PRODUCER_UNREGISTERED", Internal, FINAL, SAFE, 500, "Register every required producer with HomeBuilder::produce before opening."),
            Self::IdempotencyUnknown { .. } => ErrorSpec::new("HOST_IDEMPOTENCY_UNKNOWN", Conflict, FINAL, SAFE, 409, "Reconcile the request out of band; its receipt retired with the retention watermark."),
            Self::CyclicProducerDependency => ErrorSpec::new("HOST_MEMO_CYCLE", Validation, FINAL, ORACLE, 422, "Remove the cyclic memoized producer call."),
            Self::RecipeBinding { .. } => ErrorSpec::new("HOST_RECIPE_BINDING", Internal, FINAL, SAFE, 500, "Register every declared question exactly once with HomeBuilder::recipe before opening."),
            Self::QuestionDeclined { .. } => ErrorSpec::new("HOST_QUESTION_DECLINED", Validation, FINAL, ORACLE, 422, "Ask the recipe itself for the reason it declines."),
            Self::QuestionTooLarge => ErrorSpec::new("HOST_QUESTION_TOO_LARGE", Validation, FINAL, ORACLE, 422, "Keep encoded questions within 4096 bytes."),
            Self::EmissionOwner(_) => ErrorSpec::new("HOST_EMISSION_OWNER", Validation, FINAL, ORACLE, 422, "Make the emitted row a direct child of the producer's disclosure root."),
            Self::Schema { .. } => ErrorSpec::new("HOST_RANKED_FOOTPRINT", Validation, FINAL, ORACLE, 422, "Bind the ranked footprint or declare an explicit global barrier."),
            Self::BrokenReference(_) => ErrorSpec::new("REL_BROKEN_REFERENCE", Validation, FINAL, ORACLE, 422, "Supply a live target in the same disclosure class."),
            Self::ContestedKey { .. } => ErrorSpec::new("REL_CONTESTED_KEY", Validation, FINAL, ORACLE, 422, "Emit each owner-wide key once."),
            Self::ProducerOrder {..} => ErrorSpec::new("HOST_PRODUCER_ORDER", Validation, FINAL, ORACLE, 422, "Remove the cyclic producer dependency."),
            Self::ProducerRefused(_) => ErrorSpec::new("HOST_PRODUCER_REFUSED", Validation, FINAL, ORACLE, 422, "Change the batch so every required producer accepts what it reads."),
            Self::ProducerDefect { .. } => ErrorSpec::new("HOST_PRODUCER_DEFECT", Internal, FINAL, ORACLE, 500, "Correct the producer or its declaration."),
            Self::DerivedField { .. } => ErrorSpec::new("HOST_DERIVED_FIELD", Validation, FINAL, ORACLE, 422, "Change the values the derived field's formula reads."),
            Self::Formula { .. } => ErrorSpec::new("HOST_FORMULA_REFUSED", Validation, FINAL, SAFE, 422, "Correct the formula at the reported span: name fields of the row or its owner, of matching types, disclosed no more strictly than the field."),
            Self::OutsideFootprint { .. } => ErrorSpec::new("HOST_OUTSIDE_FOOTPRINT", Validation, FINAL, SAFE, 422, "Declare every row a memoized reading reads in its Footprint."),
            Self::UndeclaredEffect => ErrorSpec::new("HOST_UNDECLARED_EFFECT", Validation, FINAL, SAFE, 422, "Send external effects only from an action declaring `effect = external`."),
            Self::ObservationUnavailable => ErrorSpec::new("HOST_OBSERVATION_UNAVAILABLE", Conflict, RETRY, SAFE, 409, "Retry after a fresh report."),
            Self::InvalidReport => ErrorSpec::new("HOST_INVALID_REPORT", Validation, FINAL, SAFE, 422, "Use a positive increasing sequence and a representable deadline."),
            Self::ObservationCapacity => ErrorSpec::new("HOST_OBSERVATION_CAPACITY", Unavailable, FINAL, ORACLE, 503, "Review the channel entry limit on this branch."),
            Self::ScheduleFailures(_) => ErrorSpec::new("HOST_SCHEDULE_FAILURES", Unavailable, !self.is_fatal(), ORACLE, 503, "Inspect the failed schedules and their causes."),
            Self::EffectHandler { .. } => ErrorSpec::new("HOST_EFFECT_HANDLER", Unavailable, RETRY, ORACLE, 503, "Inspect the effect handler error reported to on_error."),
            Self::AnswerClosed(_) => ErrorSpec::new("HOST_ANSWER_CLOSED", Stale, FINAL, ORACLE, 409, "Ask the question again on the current head; the new row waits for a new answer."),
            Self::AnswerRefused(_) => ErrorSpec::new("HOST_ANSWER_REFUSED", Validation, FINAL, SAFE, 422, "Correct the value for the reason the answer's check names."),
            Self::LiveClosed => ErrorSpec::new("HOST_LIVE_CLOSED", Unavailable, FINAL, SAFE, 410, "Open a new live handle with Session::live or Session::changes."),
        }
    }
}
