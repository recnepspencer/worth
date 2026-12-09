//! The commit pipeline: a [`Tx`] is written and sealed off the writer lock
//! (derived outputs settle in parallel), then the zero-retry fence admits or
//! refuses it and the root delta is applied — the same apply recovery
//! replays.

mod apply;
mod authorized;
mod expect;
mod feed;
mod fence;
mod probes;
mod record;
mod root;
mod seal;
mod stages;
mod tx;
mod tx_graph;
mod tx_home;
mod tx_naming;
mod tx_scope;

pub(crate) use apply::{apply, LogPosition};
pub(crate) use expect::{expectation_digest, Expectation};
pub(crate) use fence::admit;
pub(crate) use record::{kind_of, kind_tag, sharing_fields, sharing_of, Advance, Move, RootDelta};
pub(crate) use root::DbRoot;
pub use root::MAIN;
pub(crate) use seal::{seal, store_blob, Advancing};
pub use stages::CommitStage;
pub use tx::Tx;
pub(crate) use tx_home::record_key;
