//! The commit pipeline: a [`Tx`] is written and sealed off the writer lock
//! (derived outputs settle in parallel), then the zero-retry fence admits or
//! refuses it and the root delta is applied — the same apply recovery
//! replays.

mod apply;
mod feed;
mod fence;
mod record;
mod root;
mod seal;
mod tx;
mod tx_home;

pub(crate) use apply::{apply, changes_of, LogPosition};
pub(crate) use feed::feed_indexes;
pub(crate) use fence::admit;
pub(crate) use record::{kind_of, kind_tag, sharing_fields, sharing_of, Advance, Move, RootDelta};
pub(crate) use root::DbRoot;
pub use root::MAIN;
pub(crate) use seal::{seal, Advancing};
pub use tx::Tx;
