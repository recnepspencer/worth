//! Programs: one declaration of everything an application stores, derives
//! and accepts, assembled and checked as a whole.

mod access;
mod assemble;
mod assembled;
mod bounds;
mod classes;
mod detail;
mod face;
mod follows;
mod formulas;
mod governance;
mod kind;
mod listed;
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
pub use face::{Behind, FaceOf};
pub use kind::{
    Action, Effect, Entity, Index, Naming, Observed, PairProducer, PathProducer, Producer, Query,
    Record, Relation, Rule, Settled,
};
pub use listed::{Declares, Listed, Listing, Place};
pub use parts::ProgramParts;
pub use plan::QueryAccessPlan;

use worth_authz::BranchAuthorization;

/// An application program. Declare one with `worth_program!`, and check
/// and lower it with [`ProgramDecl::of`].
// v2-guard: law-trait
pub trait WorthProgram: 'static {
    /// The persisted program name.
    const NAME: &'static str;
    const VERSION: u16;
    const PARTS: ProgramParts;
    /// The same declarations as types, which [`Declares`] is decided by.
    #[doc(hidden)]
    type Declared: listed::sealed::Entries;

    /// How every read, write and merge of the program's branches is
    /// authorized.
    fn authorization() -> BranchAuthorization;
}

pub use detail::{DetailField, DetailPayload, Detailed, NoDetail};
pub use pair::{PairDecl, WorthPairProducer};
pub use path::{PathDecl, WorthPathProducer};
pub use settled::{
    DetailOf, EndRef, JoinEnd, OpenOf, SettledDecl, SettledKey, SettledRef, WorthSettledRow,
};
