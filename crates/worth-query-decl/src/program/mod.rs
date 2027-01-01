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
mod resources;
mod settled;
mod storage;
mod structural;
mod tables;
mod uses;
mod whole_rows;

pub use access::{IndexListing, ListedOrder, QueryAccess, QueryBound, QuerySource, ValueRange};
pub use assembled::{Direction, ProgramDecl};
pub use declaration::{
    BothBound, CaseBinding, CaseBound, HostBound, ManualBound, ProgramEntry, RefusalReader,
    WorthDeclaration,
};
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
pub use resources::{HasResource, ProjectResources};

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
    fn read_refusal<R: RefusalReader>(_reader: &R) -> Option<String> {
        None
    }

    #[doc(hidden)]
    fn register_reductions<V: crate::reduction::ReductionRegistry>(_registry: &mut V) {}
    #[doc(hidden)]
    fn register_folds<V: crate::fold::FoldRegistry>(_registry: &mut V) {}
    #[doc(hidden)]
    type Declared: listed::sealed::Entries;
    #[doc(hidden)]
    type Parts: listed::sealed::Entries<listed::sealed::Members>;
    #[doc(hidden)]
    type ResourceSlots: Default + Clone + Send + Sync + 'static;
    #[doc(hidden)]
    type Resources: Clone + Send + Sync + 'static;
    #[doc(hidden)]
    fn required_resources() -> Vec<(std::any::TypeId, &'static str)> {
        Vec::new()
    }
    #[doc(hidden)]
    fn finalize_resources(slots: Self::ResourceSlots) -> Result<Self::Resources, &'static str>;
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

impl crate::handles::Principal {
    /// Admits `id` against program `P`'s principal table (its declared
    /// `#[worth(principal)]` entity table when present, otherwise the host
    /// principal table).
    pub fn in_program<P: WorthProgram>(id: worth_id::EntityId) -> Result<Self, crate::Error> {
        let expected = P::PARTS
            .entities
            .iter()
            .find(|entity| entity.is_principal())
            .map_or_else(
                || worth_id::SystemTable::HostPrincipals.table(),
                crate::decl::EntityDecl::table,
            );
        if id.table() != expected {
            return Err(crate::Error::WrongTable {
                entity: "worth.principal",
                expected,
                found: id.table(),
            });
        }
        Ok(Self::admitted(id))
    }
}
