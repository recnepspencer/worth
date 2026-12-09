//! Every positional layout relational stores: the canonical column
//! encodings of keys and row writes, and one typed row per system table
//! whose fields a reader decodes. Nothing outside this module indexes a
//! system row's fields by position; a reader decodes the typed row and
//! destructures it, every field named, so a field added to a row is a
//! compile error at each consumer until it decides what the field means.

mod directory;
mod effect;
mod grant;
mod keyed;
mod name;
mod principal;
mod schedule;
mod sharing;
mod wire;

pub(crate) use directory::DirectoryRow;
pub(crate) use effect::EffectRow;
pub(crate) use grant::GrantRow;
pub(crate) use keyed::{KeyedReceiptRow, RetentionRow};
pub(crate) use name::NameHolderRow;
pub(crate) use principal::PrincipalRow;
pub(crate) use schedule::{FrontierRow, ScheduleRow};
pub(crate) use sharing::BranchSharingRow;
pub(crate) use wire::LoggedWrite;
