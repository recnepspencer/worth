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
pub use effect_posture::{posture_key, HomePosture};
pub use effect_posture::{EffectPosture, SchedulePosture};
mod grants;
mod graph;
pub use grants::GrantWire;
mod key;
mod keyed_record;
mod lease_expiry;
mod memo;
pub(crate) mod memo_inputs;
pub use memo::MemoQuery;
pub use memo_inputs::{MemoInput, MAX_READING_UNITS};
mod read;
mod read_set;
mod space;
mod spec;
mod spill;
mod write;

pub(crate) use bundle::EntityBundle;
pub use cell::{cell, RowVersion, StoredCell, AUTHORED};
pub(crate) use cell::{phase_stamp, Atom, OUTPUTS, REPOINTED};
pub use codec::{
    decode_witnesses, settled_from, source_record, validate_emission, validate_witness,
    witness_list, ApprovalRow, BranchSharingRow, CommitWrite, CustodyRow, DerivedDispute,
    DirectoryRow, EffectInput, EffectRow, EmissionSource, GrantRow, LoggedWrite, MergeReviewRow,
    NameHolderRow, PrincipalRow, ReferenceMarkerRow, TagRow, UniqueClaimRow,
};
pub(crate) use codec::{
    ownership, witness_back, witness_basis, witness_records, EffectProgress, KeptMerge,
    KeyedReceiptRow, OwnershipRow, PayloadCell, RetentionRow, RootRank, ScheduleRow,
};
pub use codec::{EffectDisposition, LeaseState};
pub use draft::Draft;
pub(crate) use effect_index::held;
pub use effect_index::{
    dead_key, due_key, flight_key, ordered_time, policy_key, turn_key, wait_key, ALL_DESTINATIONS,
    MAX_DESTINATIONS,
};
pub use graph::{all_edges, aspect_key, class_child_id, directory_key, locate, named, Edge};
pub(crate) use graph::{
    directory_range, in_key, in_range, incident, out_key, out_range, presence_key, require,
    scope_updates, sources, targets, RECORD_REFERENCE,
};
pub(crate) use key::InertWrite;
pub use key::RESERVED_CLUSTERS;
pub use key::{cluster_of, PRESENCE};
pub use key::{key_entities, RowKey, Scope, SystemCluster, NO_ITEM};
pub use keyed_record::{
    cell_expiry, decode_expiry_target, expiry_of_key, keyed_fields, keyed_fields_at,
    keyed_record_key, keyed_record_prefix_range, keyed_row, keyed_row_parts, record_expiry_range,
    KEYED_RECORD_TABLE,
};
pub(crate) use lease_expiry::expiry_key;
pub use read::RowRead;
pub(crate) use read::{Committed, RowCursor};
pub(crate) use read_set::{ReadCheck, ReadSet};
pub use space::{aspect_of, RowChange, RowSpace};
pub(crate) use space::{RangeStamp, RowDiffed};
pub use spec::{ClusterSpec, DisclosureInput, RowMergeMode, WorkInput};
pub(crate) use spec::{OnDelete, ReferentialRule, StorageTier};
pub(crate) use spill::{key_over_budget, stays_inline};
pub use spill::{SpillKind, SpillRef, StoredValue, SPILL_THRESHOLD_BYTES};
