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
mod commit_write;
mod directory;
mod dispute;
pub use dispute::DerivedDispute;
mod effect;
mod emission;
pub(crate) use emission::{ownership, KeptMerge, OwnershipRow, RootRank};
pub use emission::{source_record, validate_emission, EmissionSource};
mod grant;
mod home;
mod keyed;
mod lease;
mod name;
mod principal;
mod schedule;
mod sharing;
mod wire;
mod witness;

pub use approval::ApprovalRow;
pub use claim::UniqueClaimRow;
pub use commit_write::CommitWrite;
pub use directory::DirectoryRow;
pub use effect::EffectDisposition;
pub use effect::{EffectInput, EffectRow};
pub(crate) use effect::{EffectProgress, PayloadCell};
pub use grant::GrantRow;
pub use home::{CustodyRow, MergeReviewRow, ReferenceMarkerRow, TagRow};
pub(crate) use keyed::{KeyedReceiptRow, RetentionRow};
pub use lease::LeaseState;
pub use name::NameHolderRow;
pub use principal::PrincipalRow;
pub(crate) use schedule::ScheduleRow;
pub use sharing::BranchSharingRow;
pub use wire::LoggedWrite;
pub use witness::{decode_witnesses, settled_from, validate_witness, witness_list};
pub(crate) use witness::{witness_back, witness_basis, witness_records};
