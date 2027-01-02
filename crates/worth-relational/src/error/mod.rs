//! The one refusal type of `worth-relational`.

use std::fmt;

use worth_authz::{BranchPolicyId, GateId};
use worth_id::{BranchId, CommitId, EntityId, HomeId, SchemaAspectId, TableId};
use worth_value::{GraphBreach, PersistentNameId};

use crate::lifecycle::HolderCensus;
use crate::naming::NameHolder;
use prose::{conflict_cause, Census, Holder, Name, Output};

mod convert;
mod prose;
mod schema;
mod spec;
pub use spec::DEFAULT_RACE_RETRY_LIMIT;

/// What changed since the action was reviewed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StalePlanReason {
    WrongBranch,
    HeadMoved,
    Expired,
    EvidenceChanged,
}
impl StalePlanReason {
    pub const fn remedy(self) -> &'static str {
        match self{
            Self::WrongBranch=>"This plan belongs to another branch. Switch back to the reviewed branch or plan again here.",
            Self::HeadMoved=>"The branch moved after review. Review its current head and submit a new plan.",
            Self::Expired=>"The review deadline passed. Refresh the case and collect new approvals.",
            Self::EvidenceChanged=>"The plan no longer matches its input or authorization. Review the action again."
        }
    }
}

/// Why a commit could not be admitted under the writer fence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConflictReason {
    /// A row or range the action read changed since it was read.
    ReadSetChanged,
    /// A row the action wrote was written by another commit since it was read.
    WriteWrite,
    /// The branch was rewound (undo or redo) after the action began.
    Rewound,
    /// The branch the action prepared against was deleted.
    BranchGone,
    /// A volatile input expired or changed before publication.
    ObservationUnavailable,
}

/// The source of a request, safe to report only after checking both heads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct BrokenReference {
    pub row: &'static str,
    pub field: &'static str,
    pub subject: EntityId,
    pub breach: ReferenceBreach,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ReferenceBreach {
    Missing,
    Withdrawn,
}

/// Why a WORTH relational operation refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    BrokenReference(crate::BrokenReference),
    ContestedKey {
        row: &'static str,
        subject: EntityId,
    },
    Id(worth_id::Error),
    Value(worth_value::Error),
    Ptree(worth_ptree::Error),
    Exec(worth_exec::Error),
    Merge(worth_merge::Error),
    Signal(worth_signal::Error),
    Authz(worth_authz::Error),
    /// The storage engine refused, including a page that failed its
    /// integrity check while a tree loaded it.
    Store(worth_store::Error),
    DecisionUnavailable,
    /// What was disclosed to answer can no longer be released to its
    /// reader: its authority moved, or a window it relied on closed, while
    /// the answer was worked out. Nothing of the answer is told.
    ReleaseUnavailable,
    TimeUnavailable,
    OutcomeUnknown(Box<Error>),
    NameTaken,
    AggregateOverflow,
    ReductionWithheld,
    SnapshotStale(CommitId),
    UnknownBranch(BranchId),
    UnknownCommit(CommitId),
    UnknownTable(TableId),
    UnknownAspect(SchemaAspectId),
    UnknownRelation(u32),
    UnknownEntity(EntityId),
    UnknownAction(u64),
    UnknownEffect(u64),
    /// An entity of `table` was given to an aspect or relation declared for another.
    WrongTable {
        expected: TableId,
        found: TableId,
    },
    /// An aspect value does not have its declared field count.
    Shape {
        aspect: SchemaAspectId,
        expected: usize,
        found: usize,
    },
    /// A cluster at or above the reserved range was named by a caller.
    ReservedCluster(u64),
    /// The schema declares the same identity twice, or refers to nothing.
    Schema(&'static str),
    /// A producer cannot carry a linked pick's disclosure to this output.
    LinkedPick {
        producer: crate::ProducerLabel,
        pick: SchemaAspectId,
    },
    ProducerOrder {
        problem: crate::OrderProblem,
        path: Box<[crate::DependencyStep]>,
    },
    /// The emitted child must be owned directly by the producer's class root.
    EmissionOwner {
        output: SchemaAspectId,
        table: TableId,
        root: TableId,
        required: TableId,
    },
    MissingRankedFootprint {
        output: SchemaAspectId,
        root: TableId,
    },
    /// Invalid creation-only governance configuration.
    InvalidInitialOwner(&'static str),
    /// An authored member changed across a frozen class boundary.
    Frozen {
        owner: EntityId,
    },
    /// Moving this owner would exceed the aggregate child budget.
    ClassMoveLimit {
        entity: EntityId,
        limit: u64,
    },
    /// A native graph law refused the write.
    Law {
        law: GraphBreach,
        entity: EntityId,
    },
    /// Two aspects of one exclusive group are present on `entity`.
    OneOf {
        entity: EntityId,
    },
    /// A field's declared range refused `entity`.
    Invariant {
        name: &'static str,
        entity: EntityId,
    },
    /// A declared scoped invariant refused the rows a movement leaves.
    RuleViolated {
        rule: &'static str,
        message: String,
    },
    /// A path a scoped invariant follows would enter more than `limit`
    /// rows; the check is refused rather than decided over part of them.
    FollowBudget {
        rule: &'static str,
        limit: usize,
    },
    /// A global record is still referenced from the heads of `branches` branches.
    StillReferencedByBranches {
        record: EntityId,
        branches: usize,
    },
    Conflict(ConflictReason),
    Contended,
    /// The branch head or movement generation is not the one the caller expected.
    HeadMoved {
        branch: BranchId,
        heads: Option<Box<(crate::BranchHead, crate::BranchHead)>>,
    },
    /// The branch's own grants are not the ones the caller expected.
    SharingMoved {
        branch: BranchId,
    },
    /// A tag frontier compare-and-set found another commit.
    TagMoved,
    /// The lease no longer satisfies the requested comparison or deadline.
    LeaseChanged,
    NothingToUndo,
    NothingToRedo,
    /// Undo would rewind past an effect that already left the home.
    EffectAlreadySent {
        effect: u64,
    },
    /// An effect claim was superseded or names a dead incarnation.
    StaleClaim {
        effect: u64,
    },
    /// The effect is not live for this branch: settled, parked, never sent
    /// from it or not in the ledger.
    EffectClosed {
        effect: u64,
    },
    /// The effect is not in a state the transition starts from.
    EffectState {
        effect: u64,
    },
    /// A read view of another home, or of another principal or purpose,
    /// was handed to this one.
    ForeignView,
    /// A provider report is pinned to another home, branch incarnation or
    /// effect than the ledger row it would settle.
    EffectPinMismatch {
        effect: u64,
    },
    /// A gesture is open on the branch.
    GestureActive(BranchId),
    /// The operation needs a gesture branch.
    NotAGesture(BranchId),
    /// The branch is a bookmark's pin: its head never moves, and it is
    /// deleted only with the bookmark.
    BranchPinned(BranchId),
    /// `main` cannot be deleted, undone past its root, or re-created.
    MainBranch,
    /// A merge left `conflicts` structural conflicts unresolved.
    MergeConflicts {
        conflicts: usize,
    },
    /// The merge plan presented is not the one previewed.
    MergePlanChanged,
    /// An ask or reliance was invalidated in the same draft.
    AskedThenChanged,
    /// The approved action input or subject has changed.
    StalePlan(StalePlanReason),
    /// The action digest has already committed.
    ActionPlanSpent,
    /// The stage at `stage` of an ordered batch refused.
    Stage {
        stage: usize,
        cause: Box<Error>,
    },
    /// A naming operation does not fit the name's lineage.
    Naming(&'static str),
    /// A birth minted a taken name. `first` is its live holder, or `second`
    /// when the actor may not see who holds it. Boxed to keep `Error` small.
    DuplicateBirth {
        identity: PersistentNameId,
        first: Box<NameHolder>,
        second: Box<NameHolder>,
    },
    /// A split or merge declared a posture its effect on the holders
    /// contradicts.
    LineagePostureMismatch {
        identity: PersistentNameId,
    },
    /// A merge keeps a name that is not one of its inputs.
    InvalidMergeKeeper {
        keeper: PersistentNameId,
    },
    /// The name was never born on this branch (or is of another kind, or
    /// names nothing the reader may see).
    UnknownName(PersistentNameId),
    /// A commit would leave `what` referring to something the branch no
    /// longer has, at `entity`: a row of an unplaced entity, a half edge,
    /// or a live name on a holder that is gone.
    DanglingReference {
        entity: EntityId,
        what: &'static str,
    },
    /// An identified relation's edge was written apart from its row, at
    /// `entity`: related or unrelated directly, or a second row holding
    /// one pair of endpoints.
    IdentifiedEdge {
        entity: EntityId,
        what: &'static str,
    },
    /// A visible frontier was left open by a declared traversal bound.
    ReachIncomplete {
        reach: &'static str,
        limit: crate::TraversalLimit,
    },
    /// The union of the declared precedences has a cycle within this owner.
    TopologicalRankCycle {
        owner: EntityId,
    },
    /// A durable image failed to decode.
    Corrupt(&'static str),
    /// A derived output refused in its producer's own domain.
    ProducerRefused(Box<crate::RefusedProducer>),
    /// A derived output's producer or declaration broke a contract.
    ProducerDefect {
        label: crate::ProducerLabel,
        subject: EntityId,
        defect: crate::ProducerDefect,
    },
    /// An index could not read the field it posts.
    IndexSource {
        index: &'static str,
    },
    /// The derived `output` of `entity` reads itself, through other
    /// outputs or directly: no settlement order exists.
    DerivedCycle {
        entity: EntityId,
        output: SchemaAspectId,
    },
    /// A grant or deny named `entity`, whose table is disclosed with its
    /// owner: it shares its owner's rights and may hold none of its own.
    CoDisclosedGrant {
        entity: EntityId,
    },
    /// A precondition the action stated about `entity` no longer holds.
    ExpectationFailed {
        entity: EntityId,
    },
    /// Effects were declared on a memory-only branch or an open gesture.
    EffectPosture {
        branch: BranchId,
    },
    /// The home is closing or closed: it admits no new holder or commit.
    HomeClosed,
    /// The home cannot close while these holders are live.
    HoldersRemain(HolderCensus),
    /// The home's single writer was poisoned by a panic or by a WAL append
    /// whose outcome is unknown.
    Poisoned,
    SpeculativeBranches,
    /// The home rolls row rules out strictly and `branch` is not yet
    /// reconciled to the program's rule set.
    BranchNeedsReconciliation {
        branch: BranchId,
    },
    /// A validated owner's upload has finished and cannot accept more bytes.
    UploadFinished,
    /// A stored blob's bytes no longer hash to their content address: the
    /// chunk `chunk` (hex) rotted or was overwritten.
    CorruptBlob {
        chunk: String,
    },
    /// Reverting `commit` would rewind `effect`, which already left the
    /// home: no commit takes back what was sent.
    ExternalEffectCannotRewind {
        commit: CommitId,
        effect: u64,
    },
    /// An emergency elevation was malformed: no reason, an unbounded or
    /// empty time, or an audit record forged by an ordinary action.
    BreakGlass(&'static str),
    /// The home's effect posture holds `effect` back: it may not be
    /// dispatched from this environment.
    EffectDispatchHeld {
        effect: u64,
    },
    /// An environment fork was asked to run under its parent's own home
    /// id: the two would send under the same idempotency keys.
    EnvironmentForkSharesHome {
        home: HomeId,
    },
    /// A branch's protection names a policy the program does not declare;
    /// every movement of the branch refuses until it names one it does.
    UnknownBranchPolicy(BranchPolicyId),
    /// The policy asks for approvals only a merge gathers, and the
    /// protection naming it admits direct writes.
    ApprovalsBypassed(BranchPolicyId),
    /// A quality gate of the target branch's policy refused the rows the
    /// movement would leave. Only a disclosed witness may accompany the public tag.
    GateRefused {
        gate: GateId,
        reason: Option<&'static str>,
        subject: Option<EntityId>,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id(e) => write!(f, "identity: {e}"),
            Self::Value(e) => write!(f, "value: {e}"),
            Self::Ptree(e) => write!(f, "tree: {e}"),
            Self::Exec(e) => write!(f, "execution: {e}"),
            Self::Merge(e) => write!(f, "merge: {e}"),
            Self::Signal(e) => write!(f, "signal: {e}"),
            Self::Authz(e) => write!(f, "authorization: {e}"),
            Self::TimeUnavailable => f.write_str("authority time unavailable"),
            Self::DecisionUnavailable => f.write_str("the decision depended on an unavailable publication"),
            Self::ReleaseUnavailable => f.write_str("release unavailable"),
            Self::OutcomeUnknown(e) => write!(f, "publication outcome unknown: {e}"),
            Self::NameTaken => f.write_str("the branch or bookmark name is already in use"),
            Self::Store(e) => write!(f, "store: {e}"),
            Self::AggregateOverflow=>f.write_str("group measure overflow"),
            Self::SnapshotStale(commit)=>write!(f,"group pin {commit} no longer has a continuous class basis"),
            Self::UnknownBranch(b) => write!(f, "branch {} does not exist; list the home's branches and name one of them", b.get()),
            Self::UnknownCommit(c) => write!(f, "commit {c} is not retained by this home"),
            Self::UnknownTable(t) => write!(f, "table {} is not declared in the schema; declare it before writing to it", t.get()),
            Self::UnknownAspect(a) => write!(f, "aspect {} is not declared in the schema; declare it on its table first", a.get()),
            Self::UnknownRelation(r) => write!(f, "relation {r} is not declared in the schema; declare it between its tables first"),
            Self::ReductionWithheld => f.write_str("a reduction input is withheld"),
            Self::UnknownEntity(e) => write!(f, "entity {} does not exist on this branch head", e.diagnostic()),
            Self::UnknownAction(a) => write!(f, "action {a} is not registered with this home; register it before running it"),
            Self::UnknownEffect(e) => write!(f, "effect {e} is not in the home effect ledger"),
            Self::WrongTable { expected, found } => write!(f, "expected an entity of table {} but got table {}", expected.get(), found.get()),
            Self::Shape { aspect, expected, found } => write!(f, "aspect {} has {expected} fields but {found} were written", aspect.get()),
            Self::ReservedCluster(c) => write!(f, "cluster {c} is reserved; application clusters lie below {}", crate::rows::RESERVED_CLUSTERS),
            Self::InvalidInitialOwner(why) => write!(f, "invalid initial owner: {why}"),
            Self::LinkedPick { producer, pick } => write!(f, "schema: {} must read linked pick {pick:?} into a scalar output on its own subject", Output(*producer)),
            Self::Schema(what) => write!(f, "schema: {what}"),
            Self::Frozen { owner } => write!(f, "the class owned by {} is frozen", owner.diagnostic()),
            Self::ClassMoveLimit { entity, limit } => write!(f, "moving {} exceeds the class move limit of {limit} children", entity.diagnostic()),
            Self::Law { law, entity } => write!(f, "the {} law refused the write at {}; read the relation's declared laws", law.name(), entity.diagnostic()),
            Self::OneOf { entity } => write!(f, "{} would hold two aspects of one exclusive group; delete the other first", entity.diagnostic()),
            Self::Invariant { name, entity } => write!(f, "invariant `{name}` refused {}", entity.diagnostic()),
            Self::RuleViolated { rule, message } => write!(f, "invariant `{rule}` refused the change: {message}"),
            Self::FollowBudget { rule, limit } => write!(f, "invariant `{rule}` follows a path entering more than {limit} rows; follow fewer or shorter paths, or keep the graph it walks smaller"),
            Self::StillReferencedByBranches { record, branches } => write!(f, "{} is still referenced from {branches} branch heads; remove those references first", record.diagnostic()),
            Self::Conflict(reason) => write!(f, "commit conflict: {}; re-run the action against the current head", conflict_cause(*reason)),
            Self::Contended => f.write_str("repeated changes prevented the write, retry later"),
            Self::HeadMoved { branch,.. } => write!(f, "branch {} moved since the head token was taken; re-read it", branch.get()),
            Self::SharingMoved { branch } => write!(f, "the grants on branch {} changed since the sharing token was taken; review them and look again", branch.get()),
            Self::LeaseChanged => f.write_str("lease changed or expired"),
            Self::TagMoved => f.write_str("the tag frontier moved; re-read it and retry the compare-and-set"),
            Self::NothingToUndo => f.write_str("the branch is at its root; there is nothing to undo"),
            Self::NothingToRedo => f.write_str("the branch has no redo tip; a new commit cleared it or nothing was undone"),
            Self::EffectAlreadySent { effect } => write!(f, "effect {effect} already left the home; undo cannot unsend it, so revert with a compensating commit"),
            Self::StaleClaim { effect } => write!(f, "the claim on effect {effect} was superseded or names a dead incarnation; discard the late result"),
            Self::EffectClosed { effect } => write!(f, "effect {effect} is not live for this branch: settled, parked or never sent from it"),
            Self::EffectState { effect } => write!(f, "effect {effect} is not in a state this transition starts from"),
            Self::ForeignView => write!(f, "the read view belongs to another home or audience; take a view of this home for the same principal and purpose"),
            Self::EffectPinMismatch { effect } => write!(f, "the report for effect {effect} is pinned to another home, branch incarnation or effect; deliver it to the home that enqueued it"),
            Self::GestureActive(b) => write!(f, "branch {} has an open gesture; adopt or cancel it first", b.get()),
            Self::NotAGesture(b) => write!(f, "branch {} is not a gesture branch", b.get()),
            Self::BranchPinned(b) => write!(f, "branch {} is a bookmark's pin and cannot change; fork from it to continue, or remove the bookmark", b.get()),
            Self::MainBranch => f.write_str("`main` cannot be deleted or re-created"),
            Self::MergeConflicts { conflicts } => write!(f, "{conflicts} merge conflicts remain; preview the merge and resolve them with a plan"),
            Self::AskedThenChanged => f.write_str("the draft changed a question or its evidence"),
            Self::StalePlan(reason) => f.write_str(reason.remedy()),
            Self::ActionPlanSpent => f.write_str("the action plan already committed"),
            Self::MergePlanChanged => f.write_str("the merge plan no longer matches the previewed digest; preview again"),
            Self::Stage { stage, cause } => write!(f, "batch stage {stage} refused: {cause}"),
            Self::Naming(why) => write!(f, "naming: {why}"),
            Self::DuplicateBirth { identity, second, .. } => write!(f, "name {} is taken, so {} cannot be born with it; retire its live holder first or give a distinct discriminator", Name(*identity), Holder(**second)),
            Self::LineagePostureMismatch { identity } => write!(f, "the posture declared for name {} does not match what the commit did to its holders", Name(*identity)),
            Self::InvalidMergeKeeper { keeper } => write!(f, "merge keeper {} is not one of the merged names", Name(*keeper)),
            Self::UnknownName(name) => write!(f, "name {} was never born on this branch", Name(*name)),
            Self::DanglingReference { entity, what } => write!(f, "referential integrity refused the commit: it would leave {what} at {}", entity.diagnostic()),
            Self::ReachIncomplete { reach, limit } => write!(f, "reach {reach} exhausted its {limit:?} bound"),
            Self::TopologicalRankCycle { owner } => write!(f, "cyclic rank constraints within owner {}", owner.diagnostic()),
            Self::IdentifiedEdge { entity, what } => write!(f, "an identified edge follows its row; refused {what} at {}", entity.diagnostic()),
            Self::Corrupt(what) => write!(f, "durable image is corrupt: {what}"),
            Self::ProducerRefused(refused) => write!(f, "derived output {} of {} refused", Output(refused.label), refused.subject.diagnostic()),
            Self::ProducerDefect { label, subject, defect } => write!(f, "derived output {} of {} broke its contract: {defect:?}", Output(*label), subject.diagnostic()),
            Self::IndexSource { index } => write!(f, "index {index} cannot read its source field"),
            Self::EmissionOwner {output, table, root, required} => write!(f, "schema: producer {output:?} emits {table:?} from class root {root:?}, but the row requires direct owner {required:?}"),
            Self::MissingRankedFootprint {output, root} => write!(f, "schema: ranked producer {output:?} on root {root:?} requires a footprint"),
            Self::BrokenReference(b) => write!(f, "{}.{} on subject {}: {:?} reference", b.row, b.field, b.subject.diagnostic(), b.breach),
            Self::ContestedKey { row, subject } => write!(f, "duplicate key for {row} on subject {}", subject.diagnostic()),
            Self::ProducerOrder {problem, path} => write!(f, "producer order {problem:?}: {path:?}"),
            Self::DerivedCycle { entity, output } => write!(f, "derived output {} of {} reads itself through other derived outputs; break the cycle", output.get(), entity.diagnostic()),
            Self::CoDisclosedGrant { entity } => write!(f, "{} is disclosed with its owner and holds no grant or deny of its own; grant on the owner", entity.diagnostic()),
            Self::ExpectationFailed { entity } => write!(f, "a precondition on {} no longer holds; re-read and retry", entity.diagnostic()),
            Self::BreakGlass(why) => write!(f, "emergency elevation refused: {why}"),
            Self::EffectPosture { branch } => write!(f, "branch {} cannot declare effects: it is memory-only or an open gesture; adopt it first", branch.get()),
            Self::HomeClosed => f.write_str("the home is closing; it admits no new session, snapshot, gesture, subscription, lease or commit"),
            Self::HoldersRemain(census) => write!(f, "the home still has live holders ({}); drop them, then close again", Census(*census)),
            Self::Poisoned => f.write_str("the home writer panicked; reopen the home"),
            Self::SpeculativeBranches => f.write_str("checkpoint backup requires durable branches and no gestures"),
            Self::BranchNeedsReconciliation { branch } => write!(f, "branch {} is not reconciled to the program's row rules and the home rolls rules out strictly; reconcile the branch first", branch.get()),
            Self::UploadFinished => f.write_str("the upload has finished; check the destination field"),
            Self::CorruptBlob { chunk } => write!(f, "blob chunk {chunk} no longer matches its content hash. Restore the blob from its source"),
            Self::ExternalEffectCannotRewind { commit, effect } => write!(f, "commit {commit} sent effect {effect}, which already left the home; answer it with a forward compensating action instead of a revert"),
            Self::EffectDispatchHeld { effect } => write!(f, "effect {effect} is held back by this environment's effect posture and cannot be dispatched"),
            Self::EnvironmentForkSharesHome { home } => write!(f, "an environment fork cannot run under its parent's home id {home}; give it a home id of its own"),
            Self::UnknownBranchPolicy(policy) => write!(f, "the branch's protection names policy {:08x}, which the program does not declare; declare it or protect the branch with a declared policy", policy.get()),
            Self::ApprovalsBypassed(policy) => write!(f, "policy {:08x} asks for approvals, which only a merge gathers, but the protection admits direct writes; forbid direct writes on the branch too", policy.get()),
            Self::GateRefused { gate, .. } => write!(f, "{gate} of the target branch's policy refused the movement; make it hold, or land it as a principal holding the gate's bypass ability"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// What interrupted the attempt before it had an answer, apart from any
    /// refusal: a stopped derived settlement is an interruption, never
    /// [`Error::ProducerRefused`].
    pub fn interruption(&self) -> Option<crate::Stop> {
        if let Self::Stage { cause, .. } = self {
            return cause.interruption();
        }
        if let Self::Exec(error) = self {
            return Some(crate::Stop::Execution(error.stop()));
        }
        matches!(self, Self::Store(_) | Self::CorruptBlob { .. }).then_some(crate::Stop::Storage)
    }
}
