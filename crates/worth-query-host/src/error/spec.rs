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

const fn row(
    code: &'static str,
    kind: RefusalKind,
    retryable: bool,
    s8: bool,
    http: u16,
    hint: &'static str,
) -> ErrorSpec {
    ErrorSpec {
        code,
        kind,
        retryable,
        s8_oracle_safe: s8,
        http_status: http,
        fix_hint: hint,
    }
}

impl Error {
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
            Self::Declaration(_) => row("HOST_DECLARATION", Validation, FINAL, SAFE, 422, "Fix the program declaration or the typed value it names."),
            Self::Authz(error) => error.spec(),
            Self::Exec(_) => row("HOST_EXECUTION_STOPPED", Unavailable, FINAL, SAFE, 503, "Raise the work budget or deadline, or narrow the request."),
            Self::Unsupported { .. } => row("HOST_UNSUPPORTED", Validation, FINAL, SAFE, 501, "Drop or remodel the declaration the front door cannot lower."),
            Self::Undeclared { .. } => row("HOST_UNDECLARED", Validation, FINAL, SAFE, 404, "Add the declaration to worth_program!."),
            Self::NotFound(_) => row("HOST_NOT_FOUND", NotFound, FINAL, SAFE, 404, "Name an entity that exists and is visible on the branch."),
            Self::Cursor(_) => row("HOST_CURSOR", Validation, FINAL, SAFE, 400, "Restart the query from its first page."),
            Self::Invariant { .. } => row("HOST_INVARIANT", Validation, FINAL, ORACLE, 409, "Change the write so the declared invariant holds."),
            Self::Contended { .. } => row("HOST_CONTENDED", Conflict, RETRY, SAFE, 409, "Retry the write later."),
            Self::NotExecuted { .. } => row("HOST_NOT_EXECUTED", Conflict, FINAL, SAFE, 409, "Match on Acted: the keyed run was replayed, is in flight or conflicts."),
            Self::UnknownBookmark => row("HOST_UNKNOWN_BOOKMARK", NotFound, FINAL, SAFE, 404, "List the bookmarks and name one of them."),
            Self::BranchName { exists: true } => row("HOST_BRANCH_NAME_TAKEN", Conflict, FINAL, ORACLE, 409, "Pick another branch name, or list the branches."),
            Self::BranchName { exists: false } => row("HOST_BRANCH_NAME_UNKNOWN", NotFound, FINAL, ORACLE, 404, "List the branches and name one of them."),
            Self::StepUpRequired(_) => row("HOST_STEP_UP_REQUIRED", Authz, FINAL, SAFE, 401, "Present a fresh step-up proof from the trusted issuer."),
            Self::Withheld { .. } => row("HOST_WITHHELD", Authz, FINAL, SAFE, 403, "Read the row through its view with PinnedSnapshot::row."),
            Self::GestureOpen(_) => row("HOST_GESTURE_OPEN", Conflict, FINAL, SAFE, 409, "Adopt or cancel the open gesture first."),
            Self::SpeculativeEffect { .. } => row("HOST_SPECULATIVE_EFFECT", Validation, FINAL, SAFE, 409, "Run the effectful action on a durable branch."),
            Self::UndeclaredWrite { .. } => row("HOST_UNDECLARED_WRITE", Validation, FINAL, SAFE, 422, "Declare the written row in the action's `writes`."),
            Self::SnapshotStale { .. } => row("HOST_SNAPSHOT_STALE", Stale, FINAL, SAFE, 409, "Pin the branch again: authority changed and the pinned commit left its branch."),
            Self::ProducerUnregistered { .. } => row("HOST_PRODUCER_UNREGISTERED", Internal, FINAL, SAFE, 500, "Register every required producer with HomeBuilder::produce before opening."),
            Self::IdempotencyUnknown { .. } => row("HOST_IDEMPOTENCY_UNKNOWN", Conflict, FINAL, SAFE, 409, "Reconcile the request out of band; its receipt retired with the retention watermark."),
            Self::ProducerRefused { .. } => row("HOST_PRODUCER_REFUSED", Validation, FINAL, ORACLE, 422, "Change the batch so every required producer accepts what it reads."),
            Self::Formula { .. } => row("HOST_FORMULA_REFUSED", Validation, FINAL, SAFE, 422, "Correct the formula at the reported span: name fields of the row or its owner, of matching types, disclosed no more strictly than the field."),
            Self::OutsideFootprint { .. } => row("HOST_OUTSIDE_FOOTPRINT", Validation, FINAL, SAFE, 422, "Declare every row a memoized reading reads in its Footprint."),
            Self::UndeclaredEffect => row("HOST_UNDECLARED_EFFECT", Validation, FINAL, SAFE, 422, "Send external effects only from an action declaring `effect = external`."),
            Self::LiveClosed => row("HOST_LIVE_CLOSED", Unavailable, FINAL, SAFE, 410, "Open a new live handle with Session::live or Session::changes."),
        }
    }
}
