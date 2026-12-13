//! The commit pipeline: a [`Tx`] is written and sealed off the writer lock
//! (derived outputs settle in parallel), then the zero-retry fence admits or
//! refuses it and the root delta is applied — the same apply recovery
//! replays.

mod apply;
mod authorized;
mod blobs;
mod detach;
pub(crate) use detach::Destination;
mod adjacency;
mod emissions;
mod expect;
mod feed;
mod fence;
mod fields;
mod governed;
mod group;
mod identified;
mod logged;
mod observations;
mod pins;
mod prefix;
mod probes;
mod record;
mod relation;
mod root;
mod seal;
mod settle;
mod splice;
mod stage;
mod stages;
mod tx;
mod tx_class;
mod tx_delegated;
mod tx_graph;
mod tx_home;
mod tx_laws;
mod tx_naming;
mod tx_scope;

pub(crate) use apply::{apply, diff_rows, LogPosition};
pub(crate) use authorized::committed_facts;
pub(crate) use blobs::unavailable;
pub use blobs::StagedBlobId;
pub(crate) use expect::{expectation_digest, Expectation};
pub(crate) use fence::admit_prepared;
pub use fields::{FieldReader, FieldWrites};
pub(crate) use governed::{with_bypass, ActionQuorum};
pub(crate) use identified::follow_identified_edges;
pub(crate) use logged::{LoggedDelta, PreparedLog};
pub use observations::ObservationRevision;
pub(crate) use observations::{Observations, Validity};
pub(crate) use pins::{SnapshotPin, SnapshotPins};
pub(crate) use record::{sharing_fields, sharing_of, Advance, DeclarationBinding, Move, RootDelta};
pub(crate) use relation::moves_relation;
pub(crate) use root::DbRoot;
pub use root::MAIN;
pub(crate) use seal::{seal, Advancing, MergeSeal, Prepared};
pub(crate) use settle::settle_unsealed;
pub(crate) use splice::{resplice, splice, Staged, Step};
pub(crate) use stage::{lanes_of, stage};
pub(crate) use stages::check_preview_changes;
pub use stages::CommitStage;
pub use tx::Tx;
pub use tx_delegated::DelegatedChange;
pub(crate) use tx_home::{record_id, record_key};
