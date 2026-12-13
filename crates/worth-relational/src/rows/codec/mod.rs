//! Every positional layout relational stores: the canonical column
//! encodings of keys and row writes, and one typed row per system table
//! whose fields a reader decodes. Nothing outside this module indexes a
//! system row's fields by position; a reader decodes the typed row and
//! destructures it, every field named, so a field added to a row is a
//! compile error at each consumer until it decides what the field means.
//! An application row's layout is its schema's, not this module's: the
//! counter merge rule, unique claims, indexes and probes read the declared
//! field of an application row by the position its schema gives.

mod approval;
mod claim;
mod directory;
mod effect;
mod emission;
pub(crate) use emission::{
    ownership, source_record, validate_emission, EmissionSource, OwnershipRow, RootRank,
};
mod grant;
mod home;
mod keyed;
mod lease;
mod name;
mod principal;
mod schedule;
mod sharing;
mod wire;

pub(crate) use approval::ApprovalRow;
pub(crate) use claim::UniqueClaimRow;
pub(crate) use directory::DirectoryRow;
pub use effect::EffectDisposition;
pub(crate) use effect::{EffectProgress, EffectRow, PayloadCell};
pub(crate) use grant::GrantRow;
pub(crate) use home::{CustodyRow, MergeReviewRow, ReferenceMarkerRow, TagRow};
pub(crate) use keyed::{KeyedReceiptRow, RetentionRow};
pub use lease::LeaseState;
pub(crate) use name::NameHolderRow;
pub(crate) use principal::PrincipalRow;
pub(crate) use schedule::{FrontierRow, ScheduleRow};
pub(crate) use sharing::BranchSharingRow;
pub(crate) use wire::LoggedWrite;
