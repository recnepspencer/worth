//! The one refusal type of `worth-relational`.

use std::fmt;

use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, TableId};

/// Which native graph law a write broke.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphLaw {
    Cardinality,
    Acyclicity,
    SelfEdge,
    Uniqueness,
    BlockedDelete,
    CrossContext,
    Symmetry,
    Orbit,
    SamePartition,
    MinReachability,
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
}

/// Why a WORTH relational operation refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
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
    /// A native graph law refused the write.
    Law {
        law: GraphLaw,
        entity: EntityId,
    },
    /// Two aspects of one exclusive group are present on `entity`.
    OneOf {
        entity: EntityId,
    },
    /// A declared single-row invariant refused `entity`.
    Invariant {
        name: &'static str,
        entity: EntityId,
    },
    /// A global record is still referenced from the heads of `branches` branches.
    StillReferencedByBranches {
        record: EntityId,
        branches: usize,
    },
    Conflict(ConflictReason),
    /// The branch head or movement generation is not the one the caller expected.
    HeadMoved {
        branch: BranchId,
    },
    /// A tag frontier compare-and-set found another commit.
    TagMoved,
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
    /// The effect is not in a state the transition starts from.
    EffectState {
        effect: u64,
    },
    /// A read view of another home was handed to this one.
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
    /// `main` cannot be deleted, undone past its root, or re-created.
    MainBranch,
    /// A merge left `conflicts` structural conflicts unresolved.
    MergeConflicts {
        conflicts: usize,
    },
    /// The merge plan presented is not the one previewed.
    MergePlanChanged,
    /// The stage at `stage` of an ordered batch refused.
    Stage {
        stage: usize,
        cause: Box<Error>,
    },
    /// A naming operation does not fit the name's lineage.
    Naming(&'static str),
    /// A durable image failed to decode.
    Corrupt(&'static str),
    /// A derived output producer refused.
    Producer(String),
    /// A precondition the action stated about `entity` no longer holds.
    ExpectationFailed {
        entity: EntityId,
    },
    /// Effects were declared on a memory-only branch or an open gesture.
    EffectPosture {
        branch: BranchId,
    },
    /// The home's single writer was poisoned by a panic or by a WAL append
    /// whose outcome is unknown.
    Poisoned,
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
            Self::Store(e) => write!(f, "store: {e}"),
            Self::UnknownBranch(b) => write!(f, "branch {} does not exist; list branches with Home::branches", b.get()),
            Self::UnknownCommit(c) => write!(f, "commit {c} is not retained by this home"),
            Self::UnknownTable(t) => write!(f, "table {} is not declared; add it with SchemaBuilder::table", t.get()),
            Self::UnknownAspect(a) => write!(f, "aspect {} is not declared; add it with SchemaBuilder::aspect", a.get()),
            Self::UnknownRelation(r) => write!(f, "relation {r} is not declared; add it with SchemaBuilder::relation"),
            Self::UnknownEntity(e) => write!(f, "entity {e} does not exist on this branch head"),
            Self::UnknownAction(a) => write!(f, "action {a} is not registered; register it with Home::register_action"),
            Self::UnknownEffect(e) => write!(f, "effect {e} is not in the home effect ledger"),
            Self::WrongTable { expected, found } => write!(f, "expected an entity of table {} but got table {}", expected.get(), found.get()),
            Self::Shape { aspect, expected, found } => write!(f, "aspect {} has {expected} fields but {found} were written", aspect.get()),
            Self::ReservedCluster(c) => write!(f, "cluster {c} is reserved; application clusters lie below {}", crate::rows::RESERVED_CLUSTERS),
            Self::Schema(what) => write!(f, "schema: {what}"),
            Self::Law { law, entity } => write!(f, "{law:?} law refused the write at {entity}; read the relation's declared laws"),
            Self::OneOf { entity } => write!(f, "{entity} would hold two aspects of one exclusive group; delete the other first"),
            Self::Invariant { name, entity } => write!(f, "invariant `{name}` refused {entity}"),
            Self::StillReferencedByBranches { record, branches } => write!(f, "{record} is still referenced from {branches} branch heads; remove those references first"),
            Self::Conflict(reason) => write!(f, "commit conflict ({reason:?}); re-run the action against the current head"),
            Self::HeadMoved { branch } => write!(f, "branch {} moved since the head token was taken; re-read it", branch.get()),
            Self::TagMoved => f.write_str("the tag frontier moved; re-read it and retry the compare-and-set"),
            Self::NothingToUndo => f.write_str("the branch is at its root; there is nothing to undo"),
            Self::NothingToRedo => f.write_str("the branch has no redo tip; a new commit cleared it or nothing was undone"),
            Self::EffectAlreadySent { effect } => write!(f, "effect {effect} already left the home; undo cannot unsend it, so revert with a compensating commit"),
            Self::StaleClaim { effect } => write!(f, "the claim on effect {effect} was superseded or names a dead incarnation; discard the late result"),
            Self::EffectState { effect } => write!(f, "effect {effect} is not in a state this transition starts from"),
            Self::ForeignView => write!(f, "the read view belongs to another home; take a view of this home"),
            Self::EffectPinMismatch { effect } => write!(f, "the report for effect {effect} is pinned to another home, branch incarnation or effect; deliver it to the home that enqueued it"),
            Self::GestureActive(b) => write!(f, "branch {} has an open gesture; adopt or cancel it first", b.get()),
            Self::NotAGesture(b) => write!(f, "branch {} is not a gesture branch", b.get()),
            Self::MainBranch => f.write_str("`main` cannot be deleted or re-created"),
            Self::MergeConflicts { conflicts } => write!(f, "{conflicts} merge conflicts remain; preview the merge and resolve them with a plan"),
            Self::MergePlanChanged => f.write_str("the merge plan no longer matches the previewed digest; preview again"),
            Self::Stage { stage, cause } => write!(f, "batch stage {stage} refused: {cause}"),
            Self::Naming(why) => write!(f, "naming: {why}"),
            Self::Corrupt(what) => write!(f, "durable image is corrupt: {what}"),
            Self::Producer(why) => write!(f, "derived output producer refused: {why}"),
            Self::ExpectationFailed { entity } => write!(f, "a precondition on {entity:?} no longer holds; re-read and retry"),
            Self::EffectPosture { branch } => write!(f, "branch {} cannot declare effects: it is memory-only or an open gesture; adopt it first", branch.get()),
            Self::Poisoned => f.write_str("the home writer panicked; reopen the home"),
        }
    }
}

impl std::error::Error for Error {}

macro_rules! from_dependency {
    ($($ty:path => $variant:ident),* $(,)?) => {$(
        impl From<$ty> for Error {
            fn from(error: $ty) -> Self {
                Self::$variant(error)
            }
        }
    )*};
}

from_dependency!(
    worth_id::Error => Id,
    worth_value::Error => Value,
    worth_ptree::Error => Ptree,
    worth_exec::Error => Exec,
    worth_merge::Error => Merge,
    worth_signal::Error => Signal,
    worth_authz::Error => Authz,
    worth_store::Error => Store,
);
