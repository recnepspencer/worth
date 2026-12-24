//! Programs: one declaration of everything an application stores, derives
//! and accepts, assembled and checked as a whole.

mod assemble;
mod assembled;
mod classes;
mod face;
mod follows;
mod formulas;
mod governance;
mod kind;
mod listed;
mod parts;
mod policy;
mod references;
mod storage;
mod tables;
mod uses;
mod whole_rows;

pub use assembled::{Direction, ProgramDecl};
pub use face::{Behind, FaceOf};
pub use kind::{
    Action, Effect, Entity, Index, Naming, Observed, Producer, Query, Record, Relation, Rule,
};
pub use listed::{Declares, Listed, Listing, Place};
pub use parts::ProgramParts;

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
