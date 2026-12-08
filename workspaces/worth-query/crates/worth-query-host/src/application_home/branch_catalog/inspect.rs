//! A schema-driven, read-only inspector of one committed basis, governed by the
//! program's [`BranchAuthorization`](super::BranchAuthorization).
//!
//! A principal that satisfies `reading(..)` is shown every application record.
//! Any other is shown, of a kind one of its granted `disclosing(..)` scopes
//! includes and a `reaching(..)` key covers, only the records it reaches and
//! only their disclosed columns; every other kind, keyless ones included, is
//! refused. No record identity is ever shown: a record is named by its unique
//! key, or, keyless and to a whole-product reader only, by an opaque handle.
//!
//! ```
//! use std::num::NonZeroUsize;
//! use worth_query_host::{facade::inspect::*, InstallableProgram, Session};
//!
//! fn browse<P: InstallableProgram>(session: &Session<'_, P>) -> Result<(), InspectDenial> {
//!     let inspect = session.inspect();
//!     let page = inspect.entities("Task", None, NonZeroUsize::new(50).unwrap())?;
//!     if let Some(first) = page.rows.first() {
//!         let hood = inspect.neighborhood("Task", &first.key, NonZeroUsize::new(16).unwrap())?;
//!         let _ = (hood.outgoing.len(), hood.incoming.len(), hood.truncated);
//!     }
//!     Ok(())
//! }
//! ```

use std::collections::BTreeMap;

mod engine;

pub(crate) use engine::disclosed_blob_field;
mod entry;
mod render;

pub use entry::{SessionInspect, SnapshotInspect};
pub(crate) use render::draw_secret;

/// The most rows a page, or edges a neighborhood, ever holds.
pub const MAX_INSPECT_PAGE: usize = 256;

/// A shown field value. Never a record identity: a reference is named by its
/// target's key, and only where the target would itself be shown.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum DynamicFieldValue {
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    /// The canonical bit pattern of the value as an `f64`.
    F64Bits(u64),
    Text(String),
    /// Only the length of an inline byte value is shown.
    BytesLen(usize),
    Secret(Option<worth_foundational::facade::SecretFieldSummary>),
    /// The target's key where it is shown, otherwise `None`.
    EntityRef(Option<String>),
    /// A deterministic rendering of any other scalar.
    Formatted(String),
}

/// One record and its shown fields, keyed by `(aspect, field)`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DynamicEntityRow {
    pub entity: String,
    /// Its canonical unique key, or an opaque handle for a keyless record.
    pub key: String,
    pub fields: BTreeMap<(String, String), DynamicFieldValue>,
}

/// One page of an entity's shown records, in key order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DynamicEntityPage {
    pub entity: String,
    pub branch_name: String,
    pub rows: Vec<DynamicEntityRow>,
    /// Where the next page starts, while one follows.
    pub next_cursor: Option<InspectCursor>,
}

/// One relation joining two shown records.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct DynamicEdge {
    pub relation: String,
    pub source_entity: String,
    pub source_key: String,
    pub target_entity: String,
    pub target_key: String,
    /// The relation's own fields, shown only to a whole-product reader.
    pub payload: BTreeMap<(String, String), DynamicFieldValue>,
}

/// A record's shown relations, one hop out and in.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DynamicNeighborhood {
    pub entity: String,
    pub key: String,
    pub outgoing: Vec<DynamicEdge>,
    pub incoming: Vec<DynamicEdge>,
    /// More shown edges exist than the limit kept, outgoing ones first.
    pub truncated: bool,
}

/// Where a page of one entity continues: the schema, the entity and the last
/// key shown, authenticated. It holds no position, identity or count.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InspectCursor(Vec<u8>);

impl InspectCursor {
    /// The cursor's bytes, to carry it elsewhere.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// A cursor carried back. One that was altered, or issued for another
    /// schema, entity or process, is refused where it is used.
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

/// Why an inspection showed nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InspectDenial {
    /// The schema declares no application entity of that name.
    UnknownEntity,
    InvalidCursor,
    /// The program declares no branch authorization, or the principal is shown
    /// no record of the entity.
    DisclosureDenied,
    /// The record is not shown: whether it is missing, of a kind withheld, or
    /// not reached is not told.
    Unavailable,
    BudgetExceeded,
    HomeClosed,
}
