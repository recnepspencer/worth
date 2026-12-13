//! The row space all three scopes share, the transient candidate a batch
//! writes into, their canonical encodings and the typed system rows.

mod bundle;
mod candidate;
mod catalog;
pub(crate) use catalog::BranchCatalog;
mod cell;
mod codec;
mod draft;
mod effect_index;
mod effect_posture;
pub(crate) use effect_posture::{posture_key, HomePosture};
pub use effect_posture::{EffectPosture, SchedulePosture};
mod grants;
mod graph;
pub(crate) use grants::GrantWire;
mod key;
mod lease_expiry;
mod read;
mod space;
mod spec;
mod write;

pub(crate) use bundle::EntityBundle;
pub(crate) use cell::{cell, phase_stamp, Atom, Cell, RowVersion, AUTHORED, OUTPUTS, REPOINTED};
pub(crate) use codec::{
    ownership, source_record, validate_emission, ApprovalRow, BranchSharingRow, CustodyRow,
    DirectoryRow, EffectProgress, EffectRow, EmissionSource, FrontierRow, GrantRow,
    KeyedReceiptRow, LoggedWrite, MergeReviewRow, NameHolderRow, OwnershipRow, PayloadCell,
    PrincipalRow, ReferenceMarkerRow, RetentionRow, RootRank, ScheduleRow, TagRow, UniqueClaimRow,
};
pub use codec::{EffectDisposition, LeaseState};
pub(crate) use draft::{Draft, ReadCheck, ReadSet};
pub(crate) use effect_index::{
    dead_key, due_key, flight_key, held, ordered_time, policy_key, turn_key, wait_key,
    ALL_DESTINATIONS, MAX_DESTINATIONS,
};
pub(crate) use graph::{
    all_edges, aspect_key, directory_key, directory_range, in_key, in_range, incident, locate,
    named, out_key, out_range, presence_key, require, scope_updates, sources, targets, Edge,
    RECORD_REFERENCE,
};
pub use key::RESERVED_CLUSTERS;
pub use key::{cluster_of, PRESENCE};
pub(crate) use key::{key_entities, InertWrite, RowKey, Scope, SystemCluster, NO_ITEM};
pub(crate) use lease_expiry::expiry_key;
pub(crate) use read::{Committed, RowCursor, RowRead};
pub(crate) use space::{aspect_of, RangeStamp, RowChange, RowSpace};
pub(crate) use spec::{ClusterSpec, DisclosureInput, OnDelete, ReferentialRule, RowMergeMode};
