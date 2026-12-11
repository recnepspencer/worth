//! The one table of stable refusal facts: every [`Error`] variant's code,
//! retry posture, S8 posture, HTTP status and fix hint.
//!
//! `retryable` means resubmitting the identical request could succeed once
//! a transient condition clears (a lock, a cache, a budget, a concurrent
//! commit, a live holder). A refusal that needs a fresh token, plan, schema
//! or value is final. A wrapped storage refusal keeps the store's facts.

use worth_id::ErrorSpec;

use super::{ConflictReason, Error};

const RETRY: bool = true;
const FINAL: bool = false;
/// The variant and its payload cannot tell twin worlds apart.
const SAFE: bool = true;
/// The variant or its payload can reveal a row, edge, name or grant the
/// principal may not observe.
const ORACLE: bool = false;

const fn row(
    code: &'static str,
    retryable: bool,
    s8_oracle_safe: bool,
    http_status: u16,
    fix_hint: &'static str,
) -> ErrorSpec {
    ErrorSpec {
        code,
        retryable,
        s8_oracle_safe,
        http_status,
        fix_hint,
    }
}

impl Error {
    /// The stable facts of this refusal: its code, whether a retry can
    /// succeed, its S8 posture, its HTTP status and a fix hint.
    #[rustfmt::skip]
    pub const fn spec(&self) -> ErrorSpec {
        match self {
            Self::Id(_) => row("REL_IDENTITY", FINAL, SAFE, 500, "Reopen the home; an identity check refused the request."),
            Self::Value(_) => row("REL_VALUE", FINAL, SAFE, 422, "Check the value's type, size and encoding."),
            Self::Ptree(_) => row("REL_SPATIAL", FINAL, SAFE, 422, "Check the spatial coordinates and box corners."),
            Self::Exec(_) => row("REL_EXECUTION_STOPPED", FINAL, SAFE, 503, "Raise the work budget or deadline, or narrow the request."),
            Self::Merge(_) => row("REL_MERGE_HISTORY", FINAL, SAFE, 409, "Re-read both branch heads and merge again."),
            Self::Signal(_) => row("REL_SIGNAL", FINAL, SAFE, 500, "Re-subscribe; the reactive graph refused the request."),
            Self::Authz(_) => row("REL_AUTHZ", FINAL, ORACLE, 403, "Ask an owner for the grant this operation needs."),
            Self::Store(error) => error.spec(),
            Self::UnknownBranch(_) => row("REL_UNKNOWN_BRANCH", FINAL, SAFE, 404, "List the home's branches and name one of them."),
            Self::UnknownCommit(_) => row("REL_UNKNOWN_COMMIT", FINAL, SAFE, 404, "Name a commit this home still retains."),
            Self::UnknownTable(_) => row("REL_UNKNOWN_TABLE", FINAL, SAFE, 404, "Declare the table in the schema before using it."),
            Self::UnknownAspect(_) => row("REL_UNKNOWN_ASPECT", FINAL, SAFE, 404, "Declare the aspect in the schema before using it."),
            Self::UnknownRelation(_) => row("REL_UNKNOWN_RELATION", FINAL, SAFE, 404, "Declare the relation in the schema before using it."),
            Self::UnknownEntity(_) => row("REL_UNKNOWN_ENTITY", FINAL, ORACLE, 404, "Name an entity that exists on the branch head."),
            Self::UnknownAction(_) => row("REL_UNKNOWN_ACTION", FINAL, SAFE, 404, "Register the action with the home before running it."),
            Self::UnknownEffect(_) => row("REL_UNKNOWN_EFFECT", FINAL, SAFE, 404, "Name an effect recorded in the home's ledger."),
            Self::WrongTable { .. } => row("REL_WRONG_TABLE", FINAL, SAFE, 422, "Pass an entity of the table the aspect or relation is declared for."),
            Self::Shape { .. } => row("REL_SHAPE", FINAL, SAFE, 422, "Write exactly the fields the aspect declares."),
            Self::ReservedCluster(_) => row("REL_RESERVED_CLUSTER", FINAL, SAFE, 422, "Use a cluster below the reserved range."),
            Self::Schema(_) => row("REL_SCHEMA", FINAL, SAFE, 422, "Fix the schema declaration the message names."),
            Self::Law { .. } => row("REL_LAW", FINAL, ORACLE, 422, "Change the write so it keeps the relation's declared laws."),
            Self::OneOf { .. } => row("REL_ONE_OF", FINAL, ORACLE, 422, "Remove the other aspect of the exclusive group first."),
            Self::Invariant { .. } => row("REL_INVARIANT", FINAL, ORACLE, 422, "Change the row so the declared invariant holds."),
            Self::RuleViolated { .. } => row("REL_RULE_VIOLATED", FINAL, ORACLE, 409, "Change the movement so the declared invariant holds over the rows it leaves."),
            Self::StillReferencedByBranches { .. } => row("REL_STILL_REFERENCED", FINAL, ORACLE, 409, "Remove the references on the other branches first."),
            Self::Conflict(ConflictReason::ReadSetChanged) => row("REL_CONFLICT_READ_SET", RETRY, ORACLE, 409, "Re-run the action against the current head."),
            Self::Conflict(ConflictReason::WriteWrite) => row("REL_CONFLICT_WRITE_WRITE", RETRY, ORACLE, 409, "Re-run the action against the current head."),
            Self::Conflict(ConflictReason::Rewound) => row("REL_CONFLICT_REWOUND", RETRY, SAFE, 409, "Re-run the action against the current head."),
            Self::Conflict(ConflictReason::BranchGone) => row("REL_CONFLICT_BRANCH_GONE", FINAL, SAFE, 409, "Run the action on a branch that still exists."),
            Self::HeadMoved { .. } => row("REL_HEAD_MOVED", FINAL, SAFE, 409, "Re-read the branch head and retry with the new token."),
            Self::TagMoved => row("REL_TAG_MOVED", FINAL, SAFE, 409, "Re-read the tag frontier and retry with the new value."),
            Self::NothingToUndo => row("REL_NOTHING_TO_UNDO", FINAL, SAFE, 409, "The branch is at its root; there is nothing to undo."),
            Self::NothingToRedo => row("REL_NOTHING_TO_REDO", FINAL, SAFE, 409, "Undo a commit before asking to redo one."),
            Self::EffectAlreadySent { .. } => row("REL_EFFECT_ALREADY_SENT", FINAL, SAFE, 409, "Revert with a compensating commit instead of undoing."),
            Self::StaleClaim { .. } => row("REL_STALE_CLAIM", FINAL, SAFE, 409, "Discard the late result; a newer claim owns the effect."),
            Self::EffectState { .. } => row("REL_EFFECT_STATE", FINAL, SAFE, 409, "Re-read the effect and request a transition its state allows."),
            Self::ForeignView => row("REL_FOREIGN_VIEW", FINAL, SAFE, 422, "Take a read view of this home for the same principal and purpose."),
            Self::EffectPinMismatch { .. } => row("REL_EFFECT_PIN_MISMATCH", FINAL, SAFE, 422, "Deliver the report to the home and branch that enqueued the effect."),
            Self::GestureActive(_) => row("REL_GESTURE_ACTIVE", FINAL, SAFE, 409, "Adopt or cancel the open gesture first."),
            Self::NotAGesture(_) => row("REL_NOT_A_GESTURE", FINAL, SAFE, 422, "Name a gesture branch."),
            Self::MainBranch => row("REL_MAIN_BRANCH", FINAL, SAFE, 422, "Leave `main` in place; act on another branch."),
            Self::MergeConflicts { .. } => row("REL_MERGE_CONFLICTS", FINAL, ORACLE, 409, "Preview the merge and resolve its conflicts with a plan."),
            Self::MergePlanChanged => row("REL_MERGE_PLAN_CHANGED", FINAL, SAFE, 409, "Preview the merge again and resubmit the new plan."),
            Self::Stage { cause, .. } => staged(cause.spec()),
            Self::Naming(_) => row("REL_NAMING", FINAL, SAFE, 422, "Change the naming operation to fit the name's lineage."),
            Self::DuplicateBirth { .. } => row("REL_DUPLICATE_BIRTH", FINAL, ORACLE, 409, "Retire the live name first or give a distinct discriminator."),
            Self::LineagePostureMismatch { .. } => row("REL_LINEAGE_POSTURE", FINAL, SAFE, 422, "Declare the posture the split or merge really has."),
            Self::InvalidMergeKeeper { .. } => row("REL_INVALID_MERGE_KEEPER", FINAL, SAFE, 422, "Keep one of the names being merged."),
            Self::UnknownName(_) => row("REL_UNKNOWN_NAME", FINAL, SAFE, 404, "Name a persistent name born on this branch."),
            Self::DanglingReference { .. } => row("REL_DANGLING_REFERENCE", FINAL, ORACLE, 422, "Keep every referenced entity, edge and name holder in the commit."),
            Self::IdentifiedEdge { .. } => row("REL_IDENTIFIED_EDGE", FINAL, ORACLE, 409, "Write an identified edge through its row, one row per pair of endpoints."),
            Self::Corrupt(_) => row("REL_CORRUPT", FINAL, SAFE, 500, "Restore the home from a replica."),
            Self::Producer(_) => row("REL_PRODUCER", FINAL, ORACLE, 500, "Fix the derived output producer that refused."),
            Self::ExpectationFailed { .. } => row("REL_EXPECTATION_FAILED", FINAL, ORACLE, 412, "Re-read the entity and state a precondition that holds."),
            Self::EffectPosture { .. } => row("REL_EFFECT_POSTURE", FINAL, SAFE, 422, "Adopt the branch before declaring effects on it."),
            Self::HomeClosed => row("REL_HOME_CLOSED", FINAL, SAFE, 503, "Reopen the home."),
            Self::HoldersRemain(_) => row("REL_HOLDERS_REMAIN", RETRY, SAFE, 409, "Drop the live holders, then close again."),
            Self::Poisoned => row("REL_POISONED", FINAL, SAFE, 503, "Reopen the home."),
            Self::BranchNeedsReconciliation { .. } => row("REL_BRANCH_NEEDS_RECONCILIATION", FINAL, SAFE, 409, "Reconcile the branch to the program's row rules, then write again."),
            Self::CorruptBlob { .. } => row("REL_CORRUPT_BLOB", FINAL, SAFE, 500, "Restore the blob from its source; its stored bytes no longer match their hash."),
            Self::ExternalEffectCannotRewind { .. } => row("REL_EFFECT_CANNOT_REWIND", FINAL, SAFE, 409, "Answer the sent effect with a forward compensating action instead."),
            Self::BreakGlass(_) => row("REL_BREAK_GLASS", FINAL, SAFE, 422, "Give a reason and a positive time of at most a day, through the elevation operation."),
            Self::EffectDispatchHeld { .. } => row("REL_EFFECT_DISPATCH_HELD", FINAL, SAFE, 409, "Set the home's effect posture to admit the effect's destination."),
            Self::EnvironmentForkSharesHome { .. } => row("REL_ENVIRONMENT_FORK_SHARES_HOME", FINAL, SAFE, 400, "Open the environment fork under a home id distinct from its parent's."),
            Self::UnknownBranchPolicy(_) => row("REL_UNKNOWN_BRANCH_POLICY", FINAL, SAFE, 409, "Declare the policy the branch's protection names, or protect the branch with a declared one."),
            Self::GateRefused { .. } => row("REL_GATE_REFUSED", FINAL, SAFE, 409, "Make the gate hold over the rows the movement leaves, or land it as a principal holding its bypass ability."),
        }
    }
}

/// A refused batch stage keeps its cause's retry, S8 and HTTP facts under
/// its own code.
const fn staged(cause: ErrorSpec) -> ErrorSpec {
    ErrorSpec {
        code: "REL_STAGE",
        retryable: cause.retryable,
        s8_oracle_safe: cause.s8_oracle_safe,
        http_status: cause.http_status,
        fix_hint: "Fix the refused stage the message names, then resubmit the batch.",
    }
}
