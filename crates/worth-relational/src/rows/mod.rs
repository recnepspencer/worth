//! The row space all three scopes share, the transient candidate a batch
//! writes into, their canonical encodings and the typed system rows.

mod candidate;
mod cell;
mod codec;
mod draft;
mod key;
mod policy;
mod read;
mod space;

pub(crate) use cell::{cell, phase_stamp, Cell, Phase, RowVersion, AUTHORED, REPOINTED};
pub(crate) use codec::{
    BranchSharingRow, DirectoryRow, EffectRow, FrontierRow, GrantRow, KeyedReceiptRow, LoggedWrite,
    NameHolderRow, PrincipalRow, ReferenceMarkerRow, RetentionRow, ScheduleRow, TagRow,
    UniqueClaimRow,
};
pub(crate) use draft::{Draft, ReadCheck, ReadSet};
pub use key::RESERVED_CLUSTERS;
pub(crate) use key::{RowKey, Scope, SystemCluster, NO_ITEM, PRESENCE};
pub(crate) use policy::{ClusterPolicy, DeleteLaw, MergeLaw};
pub(crate) use read::{Committed, RowRead};
pub(crate) use space::{RangeStamp, RowChange, RowSpace};
