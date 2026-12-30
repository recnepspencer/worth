//! Persistent naming over entities, relation edges and groups: 32-byte
//! names minted by an allocation-independent grammar, whose lineage
//! (birth, preserve, split, merge, retire, restore) lives in branch rows of
//! the one row tree beside a holder index, so naming forks, rewinds,
//! checkpoints, reopens and merges with the branch. Resolution reads
//! through the same rows, so a derived reader tracks exactly the records
//! it walked.

mod batch;
mod gates;
mod groups;
mod lineage;
mod merge;
mod name;
mod ops;
mod posture;
mod precedence;
mod record;
mod resolve;
mod split;
mod standing;
mod visibility;

pub use batch::{MergePosture, NameInput, NamingBatch};
pub use groups::GroupPart;
pub use lineage::{EntityLineage, Lineage};
pub use name::{
    EntityName, GroupName, NameHolder, NameKind, NameSpec, OfEntity, OfGroup, OfRelation,
    PersistentName, RelationEdge, RelationName,
};
pub use ops::Birth;
pub use posture::SplitPosture;
pub use record::LineageOp;
pub use resolve::{NameSelection, ResolutionSelection, ResolvedName};

pub(crate) use batch::{birth, grammar_of};
pub(crate) use gates::suppressed_sides;
pub use gates::validate_name_scope;
pub(crate) use gates::{gate_key, gate_table, gated, live_key, refresh_gates, verify_gates};
pub(crate) use name::Discriminator;
pub(crate) use ops::Naming;
pub(crate) use posture::{settle_postures, PostureCheck};
pub(crate) use precedence::{resolve_lineage, NameResolution};
pub(crate) use record::{holder_key, EmittedOrigin, MergeOrigin, SplitOrigin};
pub use record::{is_lineage_row, lineage_key, NameState, Record};
pub(crate) use resolve::{resolve_raw, resolve_selected, typed, Hidden, LineageSource};
pub use standing::held_by;
pub(crate) use standing::{
    held, held_record, lineage_record, placed, release_index, stands_in, NameRows,
};
pub(crate) use visibility::{disclosed, holder_disclosed, NameAudience};
