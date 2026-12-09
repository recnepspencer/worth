//! Programs: one declaration of everything an application stores, derives
//! and accepts, assembled and checked as a whole.

mod assemble;
mod assembled;
mod governance;
mod parts;
mod uses;

pub use assembled::ProgramDecl;
pub use parts::ProgramParts;

use worth_authz::BranchAuthorization;

use crate::Error;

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
