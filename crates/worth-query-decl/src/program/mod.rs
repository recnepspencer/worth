//! Programs: one declaration of everything an application stores, derives
//! and accepts, assembled and checked as a whole.

mod assemble;
mod assembled;
mod classes;
mod formulas;
mod governance;
mod parts;
mod policy;
mod storage;
mod tables;
mod uses;

pub use assembled::ProgramDecl;
pub use parts::ProgramParts;

use worth_authz::BranchAuthorization;

use crate::Error;

/// The program `Self` declares `D` (an entity, record, relation, action,
/// query, producer, index, rule, naming scheme or observed channel). `worth_program!` emits
/// one impl per listed declaration, and every typed host operation is
/// bounded by it, so naming an undeclared row is a compile error.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not declare `{D}`",
    label = "not listed in this program",
    note = "add `{D}` to the program's worth_program! lists"
)]
// v2-guard: law-trait
pub trait Declares<D> {}

/// The program `Self` lists `R` among its `rules`, not merely among its
/// entities or actions. `worth_program!` emits one impl per listed rule,
/// and binding a host closure to a rule is bounded by it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not list `{R}` among its rules",
    label = "not a rule of this program",
    note = "add `{R}` to the program's worth_program! `rules` list"
)]
// v2-guard: law-trait
pub trait DeclaresRule<R> {}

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
