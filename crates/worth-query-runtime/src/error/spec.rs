//! Exhaustive S8 refusal specifications, `ErrorKind` classification, and display formatting.

use std::fmt::{self, Display};

use worth_id::{ErrorSpec, RefusalKind};

use super::{EmissionOwner, Error, ErrorInner, ErrorKind, RefusalSpec};

const RETRY: bool = true;
const FINAL: bool = false;
const SAFE: bool = true;
/// The variant or its payload can reveal what the principal may not see.
const ORACLE: bool = false;

pub(super) fn error_kind(error: &Error) -> ErrorKind {
    match error.inner() {
        ErrorInner::NotFound(_)
        | ErrorInner::UnknownBookmark
        | ErrorInner::BranchName { exists: false } => ErrorKind::NotFound,
        ErrorInner::StepUpRequired(..) => ErrorKind::StepUpRequired,
        ErrorInner::Invariant(_) => ErrorKind::Invariant,
        ErrorInner::Formula(_) | ErrorInner::DerivedField { .. } => ErrorKind::Formula,
        ErrorInner::ProducerRefused(_) => ErrorKind::ProducerRefusal,
        ErrorInner::AnswerRefused(_) => ErrorKind::AnswerRefusal,
        ErrorInner::AccessDenied { .. } | ErrorInner::Withheld { .. } => ErrorKind::Unauthorized,
        ErrorInner::Exec(e) => match e.stop() {
            worth_exec::ExecutionStop::Cancelled => ErrorKind::Cancelled,
            worth_exec::ExecutionStop::BudgetExceeded
            | worth_exec::ExecutionStop::NestedBudgetExceeded => ErrorKind::BudgetExceeded,
            worth_exec::ExecutionStop::TimedOut | worth_exec::ExecutionStop::WorkerPanicked => {
                ErrorKind::Unavailable
            }
        },
        ErrorInner::DemandStopped(stop) => match stop {
            worth_exec::ExecutionStop::Cancelled => ErrorKind::Cancelled,
            worth_exec::ExecutionStop::BudgetExceeded
            | worth_exec::ExecutionStop::NestedBudgetExceeded => ErrorKind::BudgetExceeded,
            worth_exec::ExecutionStop::TimedOut | worth_exec::ExecutionStop::WorkerPanicked => {
                ErrorKind::Unavailable
            }
        },
        ErrorInner::Relational(rel) => {
            if matches!(rel.as_ref(), worth_relational::Error::ContestedKey { .. }) {
                return ErrorKind::Conflict;
            }
            match error.spec().kind {
                RefusalKind::Gate => ErrorKind::Gate,
                RefusalKind::Authz | RefusalKind::Protection | RefusalKind::Approval => {
                    ErrorKind::Unauthorized
                }
                RefusalKind::NotFound => ErrorKind::NotFound,
                RefusalKind::Conflict | RefusalKind::Stale | RefusalKind::StalePlan => {
                    ErrorKind::Conflict
                }
                RefusalKind::GraphLaw | RefusalKind::Validation => ErrorKind::Invalid,
                RefusalKind::Unavailable => match error.interruption() {
                    Some(super::Interruption::Cancelled) => ErrorKind::Cancelled,
                    Some(
                        super::Interruption::BudgetExceeded
                        | super::Interruption::NestedBudgetExceeded,
                    ) => ErrorKind::BudgetExceeded,
                    Some(
                        super::Interruption::TimedOut
                        | super::Interruption::WorkerPanicked
                        | super::Interruption::Storage,
                    )
                    | None => ErrorKind::Unavailable,
                },
                RefusalKind::Internal => ErrorKind::Internal,
            }
        }
        ErrorInner::Authz(_) => match error.spec().kind {
            RefusalKind::Gate => ErrorKind::Gate,
            RefusalKind::Authz | RefusalKind::Protection | RefusalKind::Approval => {
                ErrorKind::Unauthorized
            }
            RefusalKind::NotFound => ErrorKind::NotFound,
            RefusalKind::Conflict | RefusalKind::Stale | RefusalKind::StalePlan => {
                ErrorKind::Conflict
            }
            RefusalKind::GraphLaw | RefusalKind::Validation => ErrorKind::Invalid,
            RefusalKind::Unavailable => ErrorKind::Unavailable,
            RefusalKind::Internal => ErrorKind::Internal,
        },
        ErrorInner::Store(_) => match error.spec().kind {
            RefusalKind::NotFound => ErrorKind::NotFound,
            RefusalKind::Conflict | RefusalKind::Stale | RefusalKind::StalePlan => {
                ErrorKind::Conflict
            }
            RefusalKind::Authz | RefusalKind::Protection | RefusalKind::Approval => {
                ErrorKind::Unauthorized
            }
            RefusalKind::Gate => ErrorKind::Gate,
            RefusalKind::Validation | RefusalKind::GraphLaw => ErrorKind::Invalid,
            RefusalKind::Unavailable => ErrorKind::Unavailable,
            RefusalKind::Internal => ErrorKind::Internal,
        },
        ErrorInner::Contended { .. }
        | ErrorInner::UnresolvedConflicts(_)
        | ErrorInner::HeadMoved { .. }
        | ErrorInner::SnapshotStale { .. }
        | ErrorInner::LeaseChanged
        | ErrorInner::AnswerClosed(_)
        | ErrorInner::IdempotencyConflict
        | ErrorInner::InFlight
        | ErrorInner::BranchName { exists: true }
        | ErrorInner::IdempotencyUnknown { .. }
        | ErrorInner::ObservationUnavailable => ErrorKind::Conflict,
        ErrorInner::ReleaseUnavailable
        | ErrorInner::Indeterminate
        | ErrorInner::ObservationCapacity
        | ErrorInner::ScheduleFailures(_)
        | ErrorInner::EffectHandler { .. }
        | ErrorInner::LiveClosed => ErrorKind::Unavailable,
        ErrorInner::BatchItem { source, .. } => source.category(),
        ErrorInner::UnlawfulSummary { .. }
        | ErrorInner::ProducerUnregistered { .. }
        | ErrorInner::RecipeBinding { .. }
        | ErrorInner::ProducerDefect { .. } => ErrorKind::Internal,
        ErrorInner::ReachIncomplete { .. }
        | ErrorInner::Declaration(_)
        | ErrorInner::SpeculativeBranches
        | ErrorInner::SpeculativeCut { .. }
        | ErrorInner::RevokedLater(_)
        | ErrorInner::Unsupported { .. }
        | ErrorInner::Undeclared { .. }
        | ErrorInner::Frozen { .. }
        | ErrorInner::Cursor(_)
        | ErrorInner::UnconfinedRead
        | ErrorInner::ForeignView
        | ErrorInner::SpeculativeBranch { .. }
        | ErrorInner::NoMergeContribution
        | ErrorInner::SpeculativeEffect { .. }
        | ErrorInner::Write(_)
        | ErrorInner::ProducerOrder { .. }
        | ErrorInner::EmissionOwner(_)
        | ErrorInner::Schema { .. }
        | ErrorInner::CyclicProducerDependency
        | ErrorInner::UnbornQuestionSubject(_)
        | ErrorInner::QuestionTooLarge
        | ErrorInner::QuestionDeclined { .. }
        | ErrorInner::OutsideFootprint { .. }
        | ErrorInner::UndeclaredEffect
        | ErrorInner::InvalidReport => ErrorKind::Invalid,
    }
}

#[rustfmt::skip]
pub(super) fn refusal_spec(error: &Error) -> RefusalSpec {
    use RefusalKind::{Authz, Conflict, Internal, NotFound, Stale, Unavailable, Validation};
    match error.inner() {
        ErrorInner::BatchItem{source,..}=>source.spec(),
        ErrorInner::Relational(e) => e.spec(),
        ErrorInner::Store(e) => e.spec(),
        ErrorInner::SpeculativeCut { .. } => ErrorSpec::new("HOST_SPECULATIVE_CUT", Validation, FINAL, ORACLE, 409, "Inspect this point offline or select a durable point explicitly."),
        ErrorInner::RevokedLater(_) => ErrorSpec::new("HOST_REVOKED_LATER", Validation, FINAL, ORACLE, 409, "Apply the later revocations with later_authority, or acknowledge the reported ones; any counted as inapplicable can only be acknowledged."),
        ErrorInner::SpeculativeBranches => worth_relational::Error::SpeculativeBranches.spec(),
        ErrorInner::Declaration(_) => ErrorSpec::new("HOST_DECLARATION", Validation, FINAL, SAFE, 422, "Fix the program declaration or the typed value it names."),
        ErrorInner::Authz(e) => e.spec(),
        ErrorInner::Exec(_) | ErrorInner::DemandStopped(_) => ErrorSpec::new("HOST_EXECUTION_STOPPED", Unavailable, FINAL, SAFE, 503, "Raise the work budget or deadline, or narrow the request."),
        ErrorInner::Write(v) if v.reason==super::WriteReason::Derived => ErrorSpec::new("HOST_DERIVED_WRITE", Validation, FINAL, SAFE, 422, "Omit computed fields from the authored input."),
        ErrorInner::Unsupported { .. } => ErrorSpec::new("HOST_UNSUPPORTED", Validation, FINAL, SAFE, 501, "Check the operation and its stated requirements."),
        ErrorInner::Undeclared { .. } => ErrorSpec::new("HOST_UNDECLARED", Validation, FINAL, SAFE, 404, "Add the declaration to worth_program!."),
        ErrorInner::Frozen { owner } => worth_relational::Error::Frozen { owner: *owner }.spec(),
        ErrorInner::NotFound(_) => ErrorSpec::new("HOST_NOT_FOUND", NotFound, FINAL, SAFE, 404, "Name an entity that exists and is visible on the branch."),
        ErrorInner::Cursor(_) => ErrorSpec::new("HOST_CURSOR", Validation, FINAL, SAFE, 400, "Restart the query from its first page."),
        ErrorInner::Invariant(_) => ErrorSpec::new("HOST_INVARIANT", Validation, FINAL, ORACLE, 409, "Change the write so the declared invariant holds."),
        ErrorInner::UnresolvedConflicts(_) => ErrorSpec::new("HOST_UNRESOLVED_CONFLICTS", Conflict, FINAL, ORACLE, 409, "Resolve the listed conflicts before signing the merge."),
        ErrorInner::HeadMoved { branch,.. } => worth_relational::Error::HeadMoved { branch: *branch,heads:None }.spec(),
        ErrorInner::AccessDenied { .. } => ErrorSpec::new("HOST_ACCESS_DENIED", Authz, FINAL, SAFE, 403, "Read the owned record in an action that declares it."),
        ErrorInner::UnconfinedRead => ErrorSpec::new("HOST_UNCONFINED_READ", Validation, FINAL, SAFE, 500, "Read rows through the Reads or ProducerReads the producer is handed."),
        ErrorInner::LeaseChanged => worth_relational::Error::LeaseChanged.spec(),
        ErrorInner::ForeignView => worth_relational::Error::ForeignView.spec(),
        ErrorInner::Contended { .. } => ErrorSpec::new("HOST_CONTENDED", Conflict, RETRY, SAFE, 409, "Retry the write later."),
        ErrorInner::Indeterminate => ErrorSpec::new("INDETERMINATE", Unavailable, FINAL, SAFE, 503, "Reconcile the outcome after recovery."),
        ErrorInner::ReleaseUnavailable => ErrorSpec::new("HOST_RELEASE_UNAVAILABLE", Unavailable, FINAL, SAFE, 403, "Refresh access and repeat the read under the current permissions."),
        ErrorInner::IdempotencyConflict => ErrorSpec::new("HOST_IDEMPOTENCY_CONFLICT", Conflict, FINAL, SAFE, 409, "Choose a new key for a different request."),
        ErrorInner::InFlight => ErrorSpec::new("HOST_IN_FLIGHT", Conflict, true, SAFE, 409, "Retry the same request after publication."),
        ErrorInner::UnknownBookmark => ErrorSpec::new("HOST_UNKNOWN_BOOKMARK", NotFound, FINAL, SAFE, 404, "List the bookmarks and name one of them."),
        ErrorInner::BranchName { exists: true } => ErrorSpec::new("HOST_BRANCH_NAME_TAKEN", Conflict, FINAL, ORACLE, 409, "Pick another branch name, or list the branches."),
        ErrorInner::BranchName { exists: false } => ErrorSpec::new("HOST_BRANCH_NAME_UNKNOWN", NotFound, FINAL, ORACLE, 404, "List the branches and name one of them."),
        ErrorInner::StepUpRequired(..) => ErrorSpec::new("HOST_STEP_UP_REQUIRED", Authz, FINAL, SAFE, 401, "Present a fresh step-up proof from the trusted issuer."),
        ErrorInner::Withheld { .. } => ErrorSpec::new("HOST_WITHHELD", Authz, FINAL, SAFE, 403, "Read the row through its view with ReadHead::view."),
        ErrorInner::SpeculativeBranch { .. } => ErrorSpec::new("HOST_SPECULATIVE_BRANCH", Validation, FINAL, SAFE, 409, "Select a durable branch before acquiring its head."),
        ErrorInner::NoMergeContribution => ErrorSpec::new("HOST_NO_MERGE_CONTRIBUTION", Validation, FINAL, false, 409, "Select a source with new work."),
        ErrorInner::SpeculativeEffect { .. } => ErrorSpec::new("HOST_SPECULATIVE_EFFECT", Validation, FINAL, SAFE, 409, "Run the effectful action on a durable branch."),
        ErrorInner::Write(v) => ErrorSpec::new("HOST_UNDECLARED_WRITE", Validation, FINAL, SAFE, 422, v.reason.fix()),
        ErrorInner::ReachIncomplete { reach, limit } => worth_relational::Error::ReachIncomplete { reach, limit: *limit }.spec(),
        ErrorInner::UnlawfulSummary { .. } => ErrorSpec::new("HOST_UNLAWFUL_SUMMARY", Internal, FINAL, ORACLE, 500, "The declared summary failed its laws."),
        ErrorInner::SnapshotStale { .. } => ErrorSpec::new("HOST_SNAPSHOT_STALE", Stale, FINAL, SAFE, 409, "Pin the branch again to establish a current disclosure basis."),
        ErrorInner::ProducerUnregistered { .. } => ErrorSpec::new("HOST_PRODUCER_UNREGISTERED", Internal, FINAL, SAFE, 500, "Register every required producer with HomeBuilder::bind_producer before opening."),
        ErrorInner::IdempotencyUnknown { .. } => ErrorSpec::new("HOST_IDEMPOTENCY_UNKNOWN", Conflict, FINAL, SAFE, 409, "Reconcile the request out of band; its receipt retired with the retention watermark."),
        ErrorInner::CyclicProducerDependency => ErrorSpec::new("HOST_MEMO_CYCLE", Validation, FINAL, ORACLE, 422, "Remove the cyclic memoized producer call."),
        ErrorInner::RecipeBinding { reason,.. } => ErrorSpec::new("HOST_RECIPE_BINDING", Internal, FINAL, SAFE, 500, reason.fix()),
        ErrorInner::QuestionDeclined { .. } => ErrorSpec::new("HOST_QUESTION_DECLINED", Validation, FINAL, ORACLE, 422, "Ask the recipe itself for the reason it declines."),
        ErrorInner::QuestionTooLarge => ErrorSpec::new("HOST_QUESTION_TOO_LARGE", Validation, FINAL, ORACLE, 422, "Keep encoded questions within 4096 bytes."),
        ErrorInner::EmissionOwner(_) => ErrorSpec::new("HOST_EMISSION_OWNER", Validation, FINAL, ORACLE, 422, "Make the emitted row a direct child of the producer's disclosure root."),
        ErrorInner::Schema { .. } => ErrorSpec::new("HOST_RANKED_FOOTPRINT", Validation, FINAL, ORACLE, 422, "Bind the ranked footprint or declare an explicit global barrier."),
        ErrorInner::ProducerOrder { problem,.. } => ErrorSpec::new("HOST_PRODUCER_ORDER", Validation, FINAL, ORACLE, 422, order_fix(*problem)),
        ErrorInner::ProducerRefused(_) => ErrorSpec::new("HOST_PRODUCER_REFUSED", Validation, FINAL, ORACLE, 422, "Change the batch so every required producer accepts what it reads."),
        ErrorInner::ProducerDefect { .. } => ErrorSpec::new("HOST_PRODUCER_DEFECT", Internal, FINAL, ORACLE, 500, "Correct the producer or its declaration."),
        ErrorInner::DerivedField { .. } => ErrorSpec::new("HOST_DERIVED_FIELD", Validation, FINAL, ORACLE, 422, "Change the values the derived field's formula reads."),
        ErrorInner::Formula(_) => ErrorSpec::new("HOST_FORMULA_REFUSED", Validation, FINAL, SAFE, 422, "Correct the formula at the reported span: name fields of the row or its owner, of matching types, disclosed no more strictly than the field."),
        ErrorInner::OutsideFootprint { .. } => ErrorSpec::new("HOST_OUTSIDE_FOOTPRINT", Validation, FINAL, SAFE, 422, "Declare every row a memoized reading reads in its Footprint."),
        ErrorInner::UndeclaredEffect => ErrorSpec::new("HOST_UNDECLARED_EFFECT", Validation, FINAL, SAFE, 422, "Send external effects only from an action declaring `effect = external`."),
        ErrorInner::ObservationUnavailable => ErrorSpec::new("HOST_OBSERVATION_UNAVAILABLE", Conflict, RETRY, SAFE, 409, "Retry after a fresh report."),
        ErrorInner::InvalidReport => ErrorSpec::new("HOST_INVALID_REPORT", Validation, FINAL, SAFE, 422, "Use a positive increasing sequence and a representable deadline."),
        ErrorInner::ObservationCapacity => ErrorSpec::new("HOST_OBSERVATION_CAPACITY", Unavailable, FINAL, ORACLE, 503, "Review the channel entry limit on this branch."),
        ErrorInner::ScheduleFailures(_) => ErrorSpec::new("HOST_SCHEDULE_FAILURES", Unavailable, !error.is_fatal(), ORACLE, 503, "Inspect the failed schedules and their causes."),
        ErrorInner::EffectHandler { .. } => ErrorSpec::new("HOST_EFFECT_HANDLER", Unavailable, RETRY, ORACLE, 503, "Inspect the effect handler error reported to on_error."),
        ErrorInner::UnbornQuestionSubject(_) => ErrorSpec::new("HOST_UNBORN_QUESTION_SUBJECT", Validation, FINAL, ORACLE, 422, "commit the subject first, then ask in the next action"),
        ErrorInner::AnswerClosed(_) => ErrorSpec::new("HOST_ANSWER_CLOSED", Stale, FINAL, ORACLE, 409, "Ask the question again on the current head; the new row waits for a new answer."),
        ErrorInner::AnswerRefused(_) => ErrorSpec::new("HOST_ANSWER_REFUSED", Validation, FINAL, SAFE, 422, "Correct the value for the reason the answer's check names."),
        ErrorInner::LiveClosed => ErrorSpec::new("HOST_LIVE_CLOSED", Unavailable, FINAL, SAFE, 410, "Open a new live handle with session.watch."),
    }
}

pub(super) fn fmt_inner(inner: &ErrorInner, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match inner {
        ErrorInner::BatchItem{index,source}=>write!(f,"batch item {index}: {source}"),
        ErrorInner::Declaration(e) => write!(f, "declaration: {e}"),
        ErrorInner::Relational(e) => write!(f, "{e}"),
        ErrorInner::Store(e) => write!(f, "store: {e}"),
        ErrorInner::SpeculativeCut { point, gesture: Some(branch) } => write!(f, "active gesture on {branch:?} at recovery point {point:?}"),
        ErrorInner::RevokedLater(found) => write!(f, "the archive revokes access after recovery point {:?}: {:?}", found.point, found.later_revocations),
        ErrorInner::SpeculativeCut { point, gesture: None } => write!(f, "memory-only branch at recovery point {point:?}"),
        ErrorInner::SpeculativeBranches => worth_relational::Error::SpeculativeBranches.fmt(f),
        ErrorInner::Authz(e) => write!(f, "authorization: {e}"),
        ErrorInner::Exec(e) => write!(f, "execution stopped: {e}"),
        ErrorInner::DemandStopped(stop) => write!(f, "execution stopped: {stop:?}"),
        ErrorInner::Unsupported { item, why } => write!(f, "`{item}`: {why}"),
        ErrorInner::Undeclared { name } => write!(f, "`{name}` is not declared by the program; add it to worth_program!"),
        ErrorInner::Frozen { owner } => worth_relational::Error::Frozen { owner: *owner }.fmt(f),
        ErrorInner::NotFound(entity) => write!(f, "{} does not exist on this branch or is not visible to this principal", entity.diagnostic()),
        ErrorInner::Cursor(refusal) => write!(f, "pagination cursor refused ({refusal:?}); restart the query from its first page"),
        ErrorInner::Invariant(v) => write!(f, "invariant `{}` refused the write: {}", v.rule(), v.message()),
        ErrorInner::UnresolvedConflicts(items) => write!(f, "{} unresolved conflict(s): {}", items.len(), items.join(", ")),
        ErrorInner::HeadMoved { branch,.. } => worth_relational::Error::HeadMoved { branch: *branch,heads:None }.fmt(f),
        ErrorInner::AccessDenied { record } => write!(f, "`{record}` is owned by the actions that declare it; read it in one of them"),
        ErrorInner::UnconfinedRead => f.write_str("untracked ReadHead read in producer: use Reads or ProducerReads"),
        ErrorInner::LeaseChanged => worth_relational::Error::LeaseChanged.fmt(f),
        ErrorInner::UnbornQuestionSubject(row) => write!(f, "{} has no committed question basis; commit the subject first, then ask in the next action", row.diagnostic()),
        ErrorInner::AnswerClosed(row) => write!(f, "{} no longer waits for this answer; ask the question again", row.diagnostic()),
        ErrorInner::AnswerRefused(refusal) => refusal.fmt(f),
        ErrorInner::ForeignView => worth_relational::Error::ForeignView.fmt(f),
        ErrorInner::Contended { attempts } => write!(f, "the branch head moved under the write {attempts} times; retry later"),
        ErrorInner::Indeterminate => f.write_str("publication outcome is indeterminate"),
        ErrorInner::ReleaseUnavailable => f.write_str("access changed before the result could be released. Refresh permissions and read again"),
        ErrorInner::IdempotencyConflict => f.write_str("this key belongs to a different request. Use a new key for changed input"),
        ErrorInner::InFlight => f.write_str("this request is still being published. Retry with the same key after it finishes"),
        ErrorInner::UnknownBookmark => f.write_str("no bookmark has that name; list them with Session::bookmarks"),
        ErrorInner::BranchName { exists: true } => f.write_str("a branch already has that name; pick another"),
        ErrorInner::BranchName { exists: false } => f.write_str("no branch has that name; list them with SessionBranches::list"),
        ErrorInner::StepUpRequired(entity,_) => write!(f, "{} needs a fresh step-up proof from the home's trusted issuer", entity.diagnostic()),
        ErrorInner::Withheld { field } => write!(f, "field `{field}` is not disclosed to this reader; read the row through its view with ReadHead::view"),
        ErrorInner::SpeculativeBranch { branch } => write!(f, "branch {} is speculative; select a durable branch", branch.get()),
        ErrorInner::NoMergeContribution => f.write_str("the target already contains this contribution"),
        ErrorInner::SpeculativeEffect { action } => write!(f, "action `{action}` sends an external effect; run it on a durable branch, not a memory-only branch or an unadopted gesture"),
        ErrorInner::Write(v) => write!(f,"{v}"),
        ErrorInner::ReachIncomplete { reach, limit } => write!(f, "reach {reach} exhausted its {limit:?} bound"),
        ErrorInner::UnlawfulSummary { reduction, law } => write!(f, "summary {reduction} violates {law}"),
        ErrorInner::SnapshotStale { commit } => write!(f, "commit {commit} can no longer be disclosed on this basis; pin the branch again"),
        ErrorInner::ProducerUnregistered { producer } => write!(f, "required producer `{producer}` has no implementation; register it with HomeBuilder::bind_producer"),
        ErrorInner::IdempotencyUnknown { reason } => write!(f, "the keyed run's outcome is unknown ({reason:?}): its key predates the retention watermark and no receipt answers it; reconcile out of band, never retry blindly"),
        ErrorInner::CyclicProducerDependency => f.write_str("cyclic memoized producer dependency"),
        ErrorInner::RecipeBinding { recipe, reason } => write!(f,"question `{recipe}` ({reason:?}). {}",reason.fix()),
        ErrorInner::QuestionDeclined { recipe } => write!(f, "recipe `{recipe}` declined the question"),
        ErrorInner::QuestionTooLarge => f.write_str("encoded question exceeds 4096 bytes"),
        ErrorInner::EmissionOwner(detail) => {
            let EmissionOwner { producer, table, root, required } = detail.as_ref();
            write!(f, "schema: producer `{producer}` emits `{table}` from class root `{root}`, but the row requires direct owner `{required}`")
        }
        ErrorInner::Schema { producer, root } => write!(f, "schema: ranked producer {producer} on root table {root} requires a registered footprint or an explicit global barrier"),
        ErrorInner::ProducerOrder { problem, path } => {
            write!(f,"producer dependency {problem:?}")?;
            for step in path {write!(f,". {:?} reads {:?} from {:?} via {:?}",step.reader,step.observed,step.writer,step.reach)?;}
            write!(f,". {}",order_fix(*problem))
        },
        ErrorInner::ProducerRefused(refused) => write!(f, "required producer `{}` refused the commit over {}; read its reason with Error::producer_refusal", refused.producer(), refused.subject().diagnostic()),
        ErrorInner::ProducerDefect { producer, subject, defect } => write!(f, "producer `{producer}` broke its contract over {}: {defect:?}", subject.diagnostic()),
        ErrorInner::DerivedField { row, field, cause } => write!(f, "the derived field `{row}.{field}` has no value: {cause}"),
        ErrorInner::Formula(fault) => match fault.span() {
            Some((start, end)) => write!(f, "the formula written to `{}.{}` does not admit at bytes {start}..{end}: {}", fault.entity(), fault.field(), fault.reason()),
            None => write!(f, "the formula written to `{}.{}` does not admit: {}", fault.entity(), fault.field(), fault.reason()),
        },
        ErrorInner::OutsideFootprint { reading, row, reduction: Some(source) } => write!(f, "reading `{reading}` requires reduction `{source}` on `{row}` outside its field-only memo footprint. Add the reduction type to `reductions(...)` on the recipe"),
        ErrorInner::OutsideFootprint { reading, row, reduction: None } => write!(f, "reading `{reading}` read `{row}`, outside its declared footprint; declare it in the reading's Footprint"),
        ErrorInner::UndeclaredEffect => f.write_str("a write sent an external effect from an action that does not declare `effect = external`"),
        ErrorInner::ObservationUnavailable => f.write_str("a required observation is unavailable"),
        ErrorInner::InvalidReport => f.write_str("invalid observation sequence or deadline"),
        ErrorInner::ObservationCapacity => f.write_str("observation channel at capacity"),
        ErrorInner::ScheduleFailures(failures) => {
            for (index, (id, cause)) in failures.iter().enumerate() {
                if index != 0 {
                    f.write_str(", ")?;
                }
                write!(f, "schedule {} failed: {cause}", id.diagnostic())?;
            }
            Ok(())
        }
        ErrorInner::EffectHandler { reason } => write!(f, "effect handler failed: {reason}"),
        ErrorInner::LiveClosed => f.write_str("the live handle is closed; open another with session.watch"),
    }
}

fn order_fix(problem: worth_relational::OrderProblem) -> &'static str {
    use worth_relational::OrderProblem;
    match problem {
        OrderProblem::Cycle => "Break the cycle by removing a read along this path.",
        OrderProblem::LateInput => "Move the supplier before its reader.",
        OrderProblem::WrongRoot => "Read through the supplier's declared root.",
        OrderProblem::MissingSupplier => "Declare a producer for the observed output.",
        OrderProblem::DepthOverflow => "Shorten the producer dependency chain.",
    }
}
