//! Programs: one declaration of everything an application stores, derives
//! and accepts, assembled and checked as a whole.

mod assemble;
mod assembled;
mod classes;
mod formulas;
mod governance;
mod kind;
mod parts;
mod policy;
mod references;
mod storage;
mod tables;
mod uses;
mod whole_rows;

pub use assembled::{Direction, ProgramDecl};
pub use kind::{
    Action, Effect, Entity, Index, Naming, Observed, Producer, Query, Record, Relation, Rule,
};
pub use parts::ProgramParts;

use worth_authz::BranchAuthorization;

use crate::Error;

/// The program `Self` declares `D` as a `K`: [`Entity`], [`Record`],
/// [`Relation`], [`Action`], [`Query`], [`Producer`], [`Index`], [`Rule`],
/// [`Naming`] or [`Observed`], one per `worth_program!` list, or an
/// [`Effect`] message. `worth_program!` emits one impl per listed
/// declaration, of the kind of its list, and every typed host operation
/// is bounded by the kind it uses, so naming an undeclared row, or a type
/// listed only as another kind, is a compile error.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not declare `{D}` as `{K}`",
    label = "not declared as `{K}` by this program",
    note = "add `{D}` to the worth_program! list of kind `{K}`; a listing in another list declares another kind"
)]
// v2-guard: law-trait
pub trait Declares<K, D> {}

/// An application program. Declare one with `worth_program!`.
// v2-guard: law-trait
pub trait WorthProgram: 'static {
    /// The persisted program name.
    const NAME: &'static str;
    const VERSION: u16;
    const PARTS: ProgramParts;

    /// How every read, write and merge of the program's branches is
    /// authorized.
    fn authorization() -> BranchAuthorization;

    /// The whole program, lowered to schema descriptors and checked: every
    /// reference resolves, every law holds, every filter admits.
    fn declaration() -> Result<ProgramDecl, Error> {
        ProgramDecl::assemble(Self::NAME, Self::VERSION, &Self::PARTS)
    }
}
