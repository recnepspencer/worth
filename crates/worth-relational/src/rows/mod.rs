//! The row space all three scopes share, the transient candidate a batch
//! writes into, their canonical encodings and the typed system rows.

mod bundle;
mod candidate;
mod cell;
mod codec;
mod draft;
mod graph;
mod key;
mod lease_expiry;
mod read;
mod space;
mod spec;
mod write;

pub(crate) use bundle::EntityBundle;
pub(crate) use cell::{cell, phase_stamp, Atom, Cell, RowVersion, AUTHORED, OUTPUTS, REPOINTED};
pub use codec::LeaseState;
pub(crate) use codec::{
    ApprovalRow, BranchSharingRow, CustodyRow, DirectoryRow, EffectRow, FrontierRow, GrantRow,
    KeyedReceiptRow, LoggedWrite, MergeReviewRow, NameHolderRow, PayloadCell, PrincipalRow,
    ReferenceMarkerRow, RetentionRow, ScheduleRow, TagRow, UniqueClaimRow,
};
pub(crate) use draft::{Draft, ReadCheck, ReadSet};
pub(crate) use graph::{
    all_edges, aspect_key, directory_key, directory_range, in_key, in_range, incident, locate,
    named, out_key, out_range, presence_key, require, scope_updates, sources, targets, Edge,
    RECORD_REFERENCE,
};
pub use key::RESERVED_CLUSTERS;
pub use key::{cluster_of, PRESENCE};
pub(crate) use key::{key_entities, RowKey, Scope, SystemCluster, NO_ITEM};
pub(crate) use lease_expiry::expiry_key;
pub(crate) use read::{Committed, RowCursor, RowRead};
pub(crate) use space::{aspect_of, RangeStamp, RowChange, RowSpace};
pub(crate) use spec::{ClusterSpec, DisclosureInput, OnDelete, ReferentialRule, RowMergeMode};
