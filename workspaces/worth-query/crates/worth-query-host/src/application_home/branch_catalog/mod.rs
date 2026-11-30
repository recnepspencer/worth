//! Named branches, immutable tags and the protection of both.
//!
//! World owns every reference here: a branch and a tag are product references
//! of the Home, and their protection is judged where the reference moves or
//! ends. This module decides who may ask.
//!
//! ```
//! use worth_query_host::{facade::branches::*, InstallableProgram, Session};
//!
//! fn release<P: InstallableProgram>(admin: &Session<'_, P>) -> Result<(), BranchDenial> {
//!     let branches = admin.branches();
//!     let main = admin.branch();
//!     branches.set_protection(
//!         main,
//!         BranchProtection::protected()
//!             .forbid_direct_writes()
//!             .forbid_delete()
//!             .require_merge_ability(),
//!     )?;
//!     let head = branches.observe(main)?;
//!     let draft = branches.create_branch(main, &BranchName::new("counsel/redline-1")?, head.revision())?;
//!     branches.tag_frontier(&TagName::try_new("release/v12").map_err(BranchDenial::Name)?)?;
//!     branches.fast_forward(draft.branch(), draft.revision())?;
//!     Ok(())
//! }
//! ```

mod authorization;
mod catalog;
mod decision;
mod denial;
mod name;
mod protection;
mod reference;
mod tags;

pub use authorization::{BranchAbility, BranchAuthorization};
pub use catalog::{BranchEntry, BranchPage};
pub use denial::BranchDenial;
pub use name::{BranchName, ProductRevision};
pub use reference::{RefSpec, ResolvedRef};
pub use tags::FrontierTagging;
pub use worth_runtime_world::facade::{
    BranchProtection, BranchProtectionDenial, BranchProtectionState, FrontierTag, HomeFrontierId,
    TagName,
};

pub(crate) use tags::tagged_branch;
