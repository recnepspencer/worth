//! The one table of stable refusal facts: every [`Error`] variant's code,
//! kind, retry posture, S8 posture, HTTP status and fix hint.
//!
//! `retryable` means resubmitting the identical request could succeed once
//! a transient condition clears (a lock, a cache, a budget, a concurrent
//! commit, a live holder). A refusal that needs a fresh token, plan, schema
//! or value is final. A wrapped storage, merge or authorization refusal
//! keeps its owner's facts.

use worth_id::{ErrorSpec, RefusalKind};

use super::{ConflictReason, Error};

const RETRY: bool = true;
const FINAL: bool = false;
/// The variant and its payload cannot tell twin worlds apart.
const SAFE: bool = true;
/// The variant or its payload can reveal a row, edge, name or grant the
/// principal may not observe.
const ORACLE: bool = false;

/// Maximum attempts for a write that can start again on fresh state.
pub const DEFAULT_RACE_RETRY_LIMIT: u8 = 8;

impl Error {
    /// Only retry a proven non-publication without a caller-fixed head.
    pub fn is_lost_race(&self) -> bool {
        matches!(
            self,
            Self::HeadMoved { .. }
                | Self::Conflict(
                    ConflictReason::ReadSetChanged
                        | ConflictReason::WriteWrite
                        | ConflictReason::Rewound
                )
        )
    }

    /// A failure that stops Home work across all definitions.
    pub fn is_fatal(&self) -> bool {
        use worth_store::Error as Store;
        matches!(
            self,
            Self::HomeClosed
                | Self::Poisoned
                | Self::Corrupt(_)
                | Self::Store(Store::Crashed | Store::Poisoned)
                | Self::OutcomeUnknown(_)
        ) || matches!(self, Self::Stage { cause, .. } if cause.is_fatal())
    }

    /// The stable facts of this refusal: its code, whether a retry can
    /// succeed, its S8 posture, its HTTP status and a fix hint.
    #[rustfmt::skip]
    pub const fn spec(&self) -> ErrorSpec {
        use RefusalKind::{
            Conflict, Gate, GraphLaw, Internal, NotFound, Protection, Stale, Unavailable,
            Validation,
        };
        match self {
            Self::Id(_) => ErrorSpec::new("REL_IDENTITY", Internal, FINAL, SAFE, 500, "Reopen the home; an identity check refused the request."),
            Self::Value(_) => ErrorSpec::new("REL_VALUE", Validation, FINAL, SAFE, 422, "Check the value's type, size and encoding."),
            Self::Ptree(_) => ErrorSpec::new("REL_SPATIAL", Validation, FINAL, SAFE, 422, "Check the spatial coordinates and box corners."),
            Self::Exec(_) => ErrorSpec::new("REL_EXECUTION_STOPPED", Unavailable, FINAL, SAFE, 503, "Raise the work budget or deadline, or narrow the request."),
            Self::Merge(error) => error.spec(),
            Self::Signal(_) => ErrorSpec::new("REL_SIGNAL", Internal, FINAL, SAFE, 500, "Re-subscribe; the reactive graph refused the request."),
            Self::Authz(error) => error.spec(),
            Self::TimeUnavailable => ErrorSpec::new("REL_TIME_UNAVAILABLE", Unavailable, RETRY, SAFE, 503, "Authority time unavailable."),
            Self::DecisionUnavailable => ErrorSpec::new("REL_DECISION_UNAVAILABLE", Unavailable, RETRY, SAFE, 503, "Retry against a recovered home."),
            Self::ReleaseUnavailable => ErrorSpec::new("REL_RELEASE_UNAVAILABLE", Unavailable, FINAL, SAFE, 403, "Ask again under the authority the reader holds now."),
            Self::OutcomeUnknown(_) => ErrorSpec::new("REL_OUTCOME_UNKNOWN", Unavailable, FINAL, ORACLE, 503, "Check the recovered outcome before retrying."),
            Self::NameTaken => ErrorSpec::new("REL_NAME_TAKEN", Conflict, FINAL, ORACLE, 409, "Pick another name."),
            Self::Store(error) => error.spec(),
            Self::UnknownBranch(_) => ErrorSpec::new("REL_UNKNOWN_BRANCH", NotFound, FINAL, SAFE, 404, "List the home's branches and name one of them."),
            Self::UnknownCommit(_) => ErrorSpec::new("REL_UNKNOWN_COMMIT", NotFound, FINAL, SAFE, 404, "Name a commit this home still retains."),
            Self::UnknownTable(_) => ErrorSpec::new("REL_UNKNOWN_TABLE", Validation, FINAL, SAFE, 404, "Declare the table in the schema before using it."),
            Self::UnknownAspect(_) => ErrorSpec::new("REL_UNKNOWN_ASPECT", Validation, FINAL, SAFE, 404, "Declare the aspect in the schema before using it."),
            Self::UnknownRelation(_) => ErrorSpec::new("REL_UNKNOWN_RELATION", Validation, FINAL, SAFE, 404, "Declare the relation in the schema before using it."),
            Self::ReductionWithheld => ErrorSpec::new("REL_REDUCTION_WITHHELD", RefusalKind::Authz, FINAL, SAFE, 403, "Read a reduction whose input fields are disclosed."),
            Self::AggregateOverflow => ErrorSpec::new("REL_AGGREGATE_OVERFLOW", Internal, FINAL, ORACLE, 500, "The group exceeded its exact range."),
            Self::SnapshotStale(_) => ErrorSpec::new("REL_SNAPSHOT_STALE", Stale, FINAL, SAFE, 409, "Pin the branch again."),
            Self::UnknownEntity(_) => ErrorSpec::new("REL_UNKNOWN_ENTITY", NotFound, FINAL, ORACLE, 404, "Name an entity that exists on the branch head."),
            Self::UnknownAction(_) => ErrorSpec::new("REL_UNKNOWN_ACTION", Validation, FINAL, SAFE, 404, "Register the action with the home before running it."),
            Self::UnknownEffect(_) => ErrorSpec::new("REL_UNKNOWN_EFFECT", NotFound, FINAL, SAFE, 404, "Name an effect recorded in the home's ledger."),
            Self::WrongTable { .. } => ErrorSpec::new("REL_WRONG_TABLE", Validation, FINAL, SAFE, 422, "Pass an entity of the table the aspect or relation is declared for."),
            Self::Shape { .. } => ErrorSpec::new("REL_SHAPE", Validation, FINAL, SAFE, 422, "Write exactly the fields the aspect declares."),
            Self::ReservedCluster(_) => ErrorSpec::new("REL_RESERVED_CLUSTER", Validation, FINAL, SAFE, 422, "Use a cluster below the reserved range."),
            Self::InvalidInitialOwner(_) => ErrorSpec::new("REL_INITIAL_OWNER", Validation, FINAL, SAFE, 422, "Supply one owner with distinct nonempty grants on CreateOnly."),
            Self::EmissionOwner { .. } => ErrorSpec::new("REL_EMISSION_OWNER", Validation, FINAL, ORACLE, 422, "Make the emitted row a direct child of the producer's disclosure root."),
            Self::MissingRankedFootprint {..} => ErrorSpec::new("REL_RANKED_FOOTPRINT", Validation, FINAL, ORACLE, 422, "Bind the ranked footprint or declare a global barrier."),
            Self::LinkedPick { .. } => ErrorSpec::new("REL_LINKED_PICK", Validation, FINAL, ORACLE, 422, "Keep a linked pick's scalar output on the referencing subject."),
            Self::Schema(_) => ErrorSpec::new("REL_SCHEMA", Validation, FINAL, SAFE, 422, "Fix the schema declaration the message names."),
            Self::Frozen { .. } => ErrorSpec::new("REL_FROZEN", Protection, FINAL, SAFE, 409, "Change the owner's state in a separate commit before editing the class."),
            Self::ClassMoveLimit { .. } => ErrorSpec::new("REL_CLASS_MOVE_LIMIT", Unavailable, FINAL, ORACLE, 503, "Raise the class move child limit or move a smaller class."),
            Self::Law { .. } => ErrorSpec::new("REL_LAW", GraphLaw, FINAL, ORACLE, 422, "Change the write so it keeps the relation's declared laws."),
            Self::OneOf { .. } => ErrorSpec::new("REL_ONE_OF", Validation, FINAL, ORACLE, 422, "Remove the other aspect of the exclusive group first."),
            Self::Invariant { .. } => ErrorSpec::new("REL_INVARIANT", Validation, FINAL, ORACLE, 422, "Change the row so the declared invariant holds."),
            Self::RuleViolated { .. } => ErrorSpec::new("REL_RULE_VIOLATED", Validation, FINAL, ORACLE, 409, "Change the movement so the declared invariant holds over the rows it leaves."),
            Self::FollowBudget { .. } => ErrorSpec::new("REL_FOLLOW_BUDGET", Validation, FINAL, ORACLE, 422, "Keep each followed path within its row budget: follow fewer or shorter paths, or split the graph it walks."),
            Self::StillReferencedByBranches { .. } => ErrorSpec::new("REL_STILL_REFERENCED", GraphLaw, FINAL, ORACLE, 409, "Remove the references on the other branches first."),
            Self::Conflict(ConflictReason::ReadSetChanged) => ErrorSpec::new("REL_CONFLICT_READ_SET", Conflict, RETRY, ORACLE, 409, "Re-run the action against the current head."),
            Self::Conflict(ConflictReason::WriteWrite) => ErrorSpec::new("REL_CONFLICT_WRITE_WRITE", Conflict, RETRY, ORACLE, 409, "Re-run the action against the current head."),
            Self::Conflict(ConflictReason::Rewound) => ErrorSpec::new("REL_CONFLICT_REWOUND", Conflict, RETRY, SAFE, 409, "Re-run the action against the current head."),
            Self::Conflict(ConflictReason::ObservationUnavailable) => ErrorSpec::new("REL_OBSERVATION_UNAVAILABLE", Conflict, RETRY, SAFE, 409, "Re-run the action with a fresh report."),
            Self::Conflict(ConflictReason::BranchGone) => ErrorSpec::new("REL_CONFLICT_BRANCH_GONE", Conflict, FINAL, SAFE, 409, "Run the action on a branch that still exists."),
            Self::Contended => ErrorSpec::new("REL_CONTENDED", Conflict, RETRY, SAFE, 409, "Retry the write later."),
            Self::HeadMoved { .. } => ErrorSpec::new("REL_HEAD_MOVED", Stale, FINAL, SAFE, 409, "Re-read the branch head and retry with the new token."),
            Self::SharingMoved { .. } => ErrorSpec::new("REL_SHARING_MOVED", Stale, FINAL, ORACLE, 409, "Review who the branch is shared with, then retry with new tokens."),
            Self::LeaseChanged => ErrorSpec::new("REL_LEASE_CHANGED", Stale, FINAL, SAFE, 409, "Inspect the current lease before retrying."),
            Self::TagMoved => ErrorSpec::new("REL_TAG_MOVED", Stale, FINAL, SAFE, 409, "Re-read the tag frontier and retry with the new value."),
            Self::NothingToUndo => ErrorSpec::new("REL_NOTHING_TO_UNDO", Conflict, FINAL, SAFE, 409, "The branch is at its root; there is nothing to undo."),
            Self::NothingToRedo => ErrorSpec::new("REL_NOTHING_TO_REDO", Conflict, FINAL, SAFE, 409, "Undo a commit before asking to redo one."),
            Self::EffectAlreadySent { .. } => ErrorSpec::new("REL_EFFECT_ALREADY_SENT", Conflict, FINAL, SAFE, 409, "Revert with a compensating commit instead of undoing."),
            Self::StaleClaim { .. } => ErrorSpec::new("REL_STALE_CLAIM", Conflict, FINAL, SAFE, 409, "Discard the late result; a newer claim owns the effect."),
            Self::EffectClosed { .. } => ErrorSpec::new("REL_EFFECT_CLOSED", Conflict, FINAL, ORACLE, 409, "Decide on an effect this branch sent that is still pending or in flight."),
            Self::EffectState { .. } => ErrorSpec::new("REL_EFFECT_STATE", Conflict, FINAL, SAFE, 409, "Re-read the effect and request a transition its state allows."),
            Self::ForeignView => ErrorSpec::new("REL_FOREIGN_VIEW", Validation, FINAL, SAFE, 422, "Take a read view of this home for the same principal and purpose."),
            Self::EffectPinMismatch { .. } => ErrorSpec::new("REL_EFFECT_PIN_MISMATCH", Validation, FINAL, SAFE, 422, "Deliver the report to the home and branch that enqueued the effect."),
            Self::GestureActive(_) => ErrorSpec::new("REL_GESTURE_ACTIVE", Conflict, FINAL, SAFE, 409, "Adopt or cancel the open gesture first."),
            Self::NotAGesture(_) => ErrorSpec::new("REL_NOT_A_GESTURE", Validation, FINAL, SAFE, 422, "Name a gesture branch."),
            // That a branch is a pin says someone's bookmark stands there.
            Self::BranchPinned(_) => ErrorSpec::new("REL_BRANCH_PINNED", Protection, FINAL, ORACLE, 409, "Fork from the bookmark to continue, or remove it."),
            Self::MainBranch => ErrorSpec::new("REL_MAIN_BRANCH", Protection, FINAL, SAFE, 422, "Leave `main` in place; act on another branch."),
            Self::MergeConflicts { .. } => ErrorSpec::new("REL_MERGE_CONFLICTS", Conflict, FINAL, ORACLE, 409, "Preview the merge and resolve its conflicts with a plan."),
            Self::AskedThenChanged => ErrorSpec::new("REL_ASKED_THEN_CHANGED", RefusalKind::StalePlan, FINAL, ORACLE, 409, "Ask on a commit containing the intended changes."),
            Self::StalePlan(reason) => ErrorSpec::new("REL_STALE_PLAN", RefusalKind::StalePlan, FINAL, ORACLE, 409, reason.remedy()),
            Self::ActionPlanSpent => ErrorSpec::new("REL_ACTION_PLAN_SPENT", RefusalKind::Approval, FINAL, ORACLE, 409, "Use the original run key to retrieve its receipt."),
            Self::MergePlanChanged => ErrorSpec::new("REL_MERGE_PLAN_CHANGED", Stale, FINAL, SAFE, 409, "Preview the merge again and resubmit the new plan."),
            Self::Stage { cause, .. } => staged(cause.spec()),
            Self::Naming(_) => ErrorSpec::new("REL_NAMING", Validation, FINAL, SAFE, 422, "Change the naming operation to fit the name's lineage."),
            Self::DuplicateBirth { .. } => ErrorSpec::new("REL_DUPLICATE_BIRTH", Conflict, FINAL, ORACLE, 409, "Retire the live name first or give a distinct discriminator."),
            Self::LineagePostureMismatch { .. } => ErrorSpec::new("REL_LINEAGE_POSTURE", Validation, FINAL, SAFE, 422, "Declare the posture the split or merge really has."),
            Self::InvalidMergeKeeper { .. } => ErrorSpec::new("REL_INVALID_MERGE_KEEPER", Validation, FINAL, SAFE, 422, "Keep one of the names being merged."),
            Self::UnknownName(_) => ErrorSpec::new("REL_UNKNOWN_NAME", NotFound, FINAL, SAFE, 404, "Name a persistent name born on this branch."),
            Self::DanglingReference { .. } => ErrorSpec::new("REL_DANGLING_REFERENCE", GraphLaw, FINAL, ORACLE, 422, "Keep every referenced entity, edge and name holder in the commit."),
            Self::ReachIncomplete { .. } => ErrorSpec::new("REL_REACH_INCOMPLETE", GraphLaw, FINAL, ORACLE, 422, "Increase the declared traversal bound."),
            Self::TopologicalRankCycle { .. } => ErrorSpec::new("REL_TOPOLOGICAL_RANK_CYCLE", GraphLaw, FINAL, ORACLE, 409, "Remove a cyclic precedence within the rank owner."),
            Self::IdentifiedEdge { .. } => ErrorSpec::new("REL_IDENTIFIED_EDGE", GraphLaw, FINAL, ORACLE, 409, "Write an identified edge through its row, one row per pair of endpoints."),
            Self::Corrupt(_) => ErrorSpec::new("REL_CORRUPT", Internal, FINAL, SAFE, 500, "Restore the home from a replica."),
            Self::ProducerRefused(_) => ErrorSpec::new("REL_PRODUCER_REFUSED", Validation, FINAL, ORACLE, 422, "Change the batch so the refusing output accepts what it reads."),
            Self::ProducerDefect { .. } => ErrorSpec::new("REL_PRODUCER_DEFECT", Internal, FINAL, ORACLE, 500, "Fix the producer or its declaration."),
            Self::IndexSource { .. } => ErrorSpec::new("REL_INDEX_SOURCE", Validation, FINAL, ORACLE, 422, "Store a value the index can read."),
            Self::BrokenReference(_) => ErrorSpec::new("REL_BROKEN_REFERENCE", Validation, FINAL, ORACLE, 422, "Supply a live target in the same disclosure class."),
            Self::ContestedKey { .. } => ErrorSpec::new("REL_CONTESTED_KEY", Validation, FINAL, ORACLE, 422, "Emit each owner-wide key once."),
            Self::ProducerOrder {..} => ErrorSpec::new("REL_PRODUCER_ORDER", GraphLaw, FINAL, ORACLE, 422, "Break the producer stage cycle."),
            Self::DerivedCycle { .. } => ErrorSpec::new("REL_DERIVED_CYCLE", GraphLaw, FINAL, ORACLE, 422, "Break the cycle: no derived output may read itself through other outputs."),
            Self::CoDisclosedGrant { .. } => ErrorSpec::new("REL_CO_DISCLOSED_GRANT", Validation, FINAL, SAFE, 422, "Grant or deny on the owner the entity is disclosed with."),
            Self::ExpectationFailed { .. } => ErrorSpec::new("REL_EXPECTATION_FAILED", Stale, FINAL, ORACLE, 412, "Re-read the entity and state a precondition that holds."),
            Self::EffectPosture { .. } => ErrorSpec::new("REL_EFFECT_POSTURE", Validation, FINAL, SAFE, 422, "Adopt the branch before declaring effects on it."),
            Self::HomeClosed => ErrorSpec::new("REL_HOME_CLOSED", Unavailable, FINAL, SAFE, 503, "Reopen the home."),
            Self::HoldersRemain(_) => ErrorSpec::new("REL_HOLDERS_REMAIN", Conflict, RETRY, SAFE, 409, "Drop the live holders, then close again."),
            Self::Poisoned => ErrorSpec::new("REL_POISONED", Internal, FINAL, SAFE, 503, "Reopen the home."),
            Self::SpeculativeBranches => ErrorSpec::new("REL_SPECULATIVE_BRANCHES", Validation, FINAL, SAFE, 409, "Adopt or discard speculative branches before backup."),
            Self::BranchNeedsReconciliation { .. } => ErrorSpec::new("REL_BRANCH_NEEDS_RECONCILIATION", Stale, FINAL, SAFE, 409, "Reconcile the branch to the program's row rules, then write again."),
            Self::UploadFinished => ErrorSpec::new("REL_UPLOAD_FINISHED", Unavailable, RETRY, SAFE, 503, "Check the destination field before retrying a completed upload."),
            Self::CorruptBlob { .. } => ErrorSpec::new("REL_CORRUPT_BLOB", Internal, FINAL, SAFE, 500, "Restore the blob from its source; its stored bytes no longer match their hash."),
            Self::ExternalEffectCannotRewind { .. } => ErrorSpec::new("REL_EFFECT_CANNOT_REWIND", Conflict, FINAL, SAFE, 409, "Answer the sent effect with a forward compensating action instead."),
            Self::BreakGlass(_) => ErrorSpec::new("REL_BREAK_GLASS", Validation, FINAL, SAFE, 422, "Give a reason and a positive time of at most a day, through the elevation operation."),
            Self::EffectDispatchHeld { .. } => ErrorSpec::new("REL_EFFECT_DISPATCH_HELD", Protection, FINAL, SAFE, 409, "Set the home's effect posture to admit the effect's destination."),
            Self::EnvironmentForkSharesHome { .. } => ErrorSpec::new("REL_ENVIRONMENT_FORK_SHARES_HOME", Validation, FINAL, SAFE, 400, "Open the environment fork under a home id distinct from its parent's."),
            Self::UnknownBranchPolicy(_) => ErrorSpec::new("REL_UNKNOWN_BRANCH_POLICY", Validation, FINAL, SAFE, 409, "Declare the policy the branch's protection names, or protect the branch with a declared one."),
            Self::ApprovalsBypassed(_) => ErrorSpec::new("REL_APPROVALS_BYPASSED", Validation, FINAL, SAFE, 409, "Forbid direct writes on a branch whose policy asks for approvals."),
            Self::GateRefused { reason, subject, .. } => ErrorSpec { gate_reason: *reason, gate_subject: *subject, ..ErrorSpec::new("REL_GATE_REFUSED", Gate, FINAL, reason.is_some(), 409, "Make the gate hold over the rows the movement leaves, or land it as a principal holding its bypass ability.") },
        }
    }
}

/// A refused batch stage keeps its cause's retry, S8 and HTTP facts under
/// its own code.
const fn staged(cause: ErrorSpec) -> ErrorSpec {
    ErrorSpec {
        code: "REL_STAGE",
        gate_reason: cause.gate_reason,
        gate_subject: cause.gate_subject,
        kind: cause.kind,
        retryable: cause.retryable,
        s8_oracle_safe: cause.s8_oracle_safe,
        http_status: cause.http_status,
        fix_hint: "Fix the refused stage the message names, then resubmit the batch.",
    }
}
