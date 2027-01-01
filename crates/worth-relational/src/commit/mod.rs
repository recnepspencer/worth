//! The commit pipeline: a [`Tx`] is written and sealed off the writer lock
//! (derived outputs settle in parallel), then the zero-retry fence admits or
//! refuses it and the root delta is applied — the same apply recovery
//! replays.

mod apply;
mod authorized;
mod birth;
mod blobs;
mod catalog_reads;
mod detach;
mod disputes;
pub use detach::Destination;
pub(crate) use disputes::DisputePair;
mod adjacency;
mod emissions;
pub use emissions::Remap;
mod expect;
mod feed;
mod fence;
mod fields;
mod fresh_auth;
mod frozen;
mod governed;
mod group;
mod identified;
mod logged;
mod movement;
mod observations;
mod opened;
mod pins;
mod prefix;
mod probes;
mod record;
mod rehearsal;
mod relation;
mod resettle;
mod root;
mod seal;
mod settle;
mod spills;
mod splice;
pub(crate) use splice::effect_id;
mod stage;
mod stages;
mod submission;
mod topological;
mod tx;
mod tx_class;
mod tx_delegated;
mod tx_governance;
pub use tx_governance::ProtectedBranch;
mod tx_graph;
mod tx_home;
mod tx_laws;
mod tx_naming;
mod tx_scope;
mod tx_standing;
mod tx_stored;
mod witnessed;
pub use witnessed::part_row;

pub use apply::{apply, diff_rows, LogPosition};
pub(crate) use authorized::committed_facts;
pub use birth::TxNonce;
pub use blobs::unavailable;
pub use blobs::StagedBlobId;
pub use expect::{expectation_digest, Expectation};
pub(crate) use fence::admit_prepared;
pub use fields::{FieldReader, FieldWrites};
pub use fresh_auth::{FreshAuthSpend, PendingSpends};
pub use governed::{with_bypass, SupplyRight};
pub(crate) use governed::{ActionQuorum, CaseSeal};
pub use logged::{LoggedDelta, PreparedLog};
pub use movement::{sharing_fields, sharing_of, Move};
pub(crate) use observations::Observations;
pub use observations::{EffectFence, EffectQuestion, GateFence, ObservationRevision, Validity};
pub use pins::{SnapshotPin, SnapshotPins};
pub use record::{Advance, DeclarationBinding, RefOp, RootDelta};
pub use rehearsal::Rehearsal;
pub(crate) use relation::keeps_epoch;
pub use relation::moves_relation;
pub use root::DbRoot;
pub use root::MAIN;
pub(crate) use seal::seal;
pub use seal::{Advancing, MergeSeal, Prepared, ReplayReview};
pub use settle::settle_unsealed;
pub use spills::keep_spills;
pub use splice::{lanes_of, resplice, splice, Staged, Step};
pub use stage::stage;
pub use stages::check_preview_changes;
pub use stages::CommitStage;
pub use tx::Tx;
pub use tx_delegated::DelegatedChange;
pub use tx_home::{record_id, record_key};

impl Prepared {
    /// Seal once before Home queues a submission or takes its lanes.
    pub fn seal_tx(
        tx: Tx,
        merge: Option<MergeSeal<'_>>,
        disclose: Option<&crate::constraints::GateDisclosure<'_>>,
        policy: worth_exec::ExecutionRequestPolicy,
        blobs: &worth_store::BlobStore,
        now: &dyn Fn() -> Result<worth_value::Timestamp, crate::Error>,
    ) -> Result<Self, crate::Error> {
        seal(tx, merge, disclose, policy, blobs, now)
    }
}
