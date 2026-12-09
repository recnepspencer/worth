//! Persistent naming: binary 32-byte names whose lineage (create, preserve,
//! split, merge, retire, restore) lives in branch rows, minted in Kahn order
//! and merged with structural precedence over amendments.

mod batch;
mod lineage;
mod precedence;

pub(crate) use batch::read as read_lineage;
pub use batch::{NameInput, NamingBatch};
pub use lineage::{Lineage, LineageOp};
pub(crate) use precedence::{resolve_lineage, NameResolution};

use crate::rows::{Scope, SystemCluster};

/// Whether `key` holds a lineage record.
pub(crate) fn is_lineage_row(key: &crate::rows::RowKey) -> bool {
    key.scope() == Scope::Branch && key.cluster() == SystemCluster::Names.id()
}
