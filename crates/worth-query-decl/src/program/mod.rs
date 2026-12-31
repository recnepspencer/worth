//! Programs: one declaration of everything an application stores, derives
//! and accepts, assembled and checked as a whole.

mod access;
mod capabilities;
pub use capabilities::{
    __Used, __UsedQuestion, Departures, Disputes, EarlierPresence, EvaluatesField, Includes,
    Probes, ProbesEarlier, Ranked, Reaches, ReadAt, ReadSlot, ReadsDeparting, ReadsEarlierField,
    ReadsField, ReadsFold, ReadsIncoming, ReadsLinked, ReadsNames, ReadsOutgoing, ReadsPredecessor,
    ReadsPresence, ReadsReduction, RowWriter, Scalar, SettledProducer, Shares, Targets, Uses,
    UsesEarlier, WitnessFields, WorthCheck, WorthReadSet,
};
mod assemble;
mod assembled;
mod bounds;
mod classes;
mod cohorts;
pub(crate) mod declaration;
mod detail;
mod face;
mod follows;
mod formulas;
mod governance;
mod kind;
mod listed;
mod outputs;
mod pair;
mod pairs;
mod parts;
mod path;
mod paths;
mod plan;
mod policy;
mod references;
mod settled;
mod storage;
mod structural;
mod tables;
mod uses;
mod whole_rows;

pub use access::{IndexListing, ListedOrder, QueryAccess, QueryBound, QuerySource, ValueRange};
pub use assembled::{Direction, ProgramDecl};
pub use declaration::{CaseBinding, HostBound, ManualBound, ProgramEntry, WorthDeclaration};
pub use face::{Behind, FaceOf};
pub use kind::{
    AbilitySet, Action, Binding, Branch, Effect, Entity, Fold, Index, Naming, Observed,
    PairProducer, PathProducer, Policy, Producer, Query, Reach, Record, Reduction, Relation, Rule,
    Settled,
};
pub use listed::{
    Contains, Declares, InlineIndexOf, InlineRelationOf, ListedIn, Listing, Member, PartAt, Place,
};
pub use parts::ProgramParts;
pub use plan::QueryAccessPlan;

use crate::authz::BranchAuthorization;

/// A scope has one role. Even a hand-written scope cannot implement both
/// traits and acquire whole-program operations through a part handle.
#[doc(hidden)]
pub struct ScopeKind<const WHOLE: bool>;

/// A program or a part. Its own declarations and the scopes visible to it
/// are separate lists. An imported part never copies its dependencies.
// v2-guard: law-trait
pub trait ProgramScope: 'static {
    #[doc(hidden)]
    type Kind;
    const OWN: ProgramParts;
    #[doc(hidden)]
    fn register_reductions<V: crate::reduction::ReductionRegistry>(_registry: &mut V) {}
    #[doc(hidden)]
    fn register_folds<V: crate::fold::FoldRegistry>(_registry: &mut V) {}
    #[doc(hidden)]
    type Declared: listed::sealed::Entries;
    #[doc(hidden)]
    type Parts: listed::sealed::Entries<listed::sealed::Members>;
}

/// A domain declared by `worth_part!`. Its scope includes its own entries
/// and the parts it explicitly uses.
// v2-guard: law-trait
pub trait WorthPart: ProgramScope<Kind = ScopeKind<false>> {}

/// An application program. Declare one with `worth_program!`, and check
/// and lower it with [`ProgramDecl::of`].
// v2-guard: law-trait
pub trait WorthProgram:
    ProgramScope<Kind = ScopeKind<true>, Parts: listed::sealed::Complete<Self>> + Contains<Self> + Sized
{
    /// The persisted program name.
    const NAME: &'static str;
    const VERSION: u16;
    /// The whole program, with each part included exactly once.
    const PARTS: ProgramParts = Self::OWN;

    /// How every read, write and merge of the program's branches is
    /// authorized.
    fn authorization() -> BranchAuthorization;
}

pub use detail::{DetailPayload, Detailed, NoDetail};
pub use pair::{PairDecl, WorthPairProducer};
pub use path::{PathDecl, WorthPathProducer};
pub use settled::{
    DetailOf, DetailRefusalOf, EndRef, JoinEnd, OpenOf, SettledDecl, SettledKey, SettledRef,
    WitnessedProducer, WorthSettledRow,
};

mod address;
pub use address::{SubjectAddress, SubjectRef};
