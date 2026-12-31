//! Records: aspects attached to an entity, and keyed global
//! records that have no generational identity.

use worth_value::SchemaDescriptor;

use super::action::Reads;
use super::entity::{RowScope, WorthEntity};
use super::index::IndexDecl;
use crate::row::{lower, FieldDecl, WorthRow};
use crate::Error;

/// Where a record's rows live.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordPlacement {
    /// An independently mergeable aspect of each row of the named entity;
    /// it shares the entity's scope.
    Aspect { of: &'static str },
    /// Rows of their own in `scope`, identified by the key fields.
    Keyed {
        scope: RowScope,
        key: &'static [u16],
    },
}

/// Who reads a keyed record's rows. Governance, on the home owner's own
/// authority, reads every record.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RecordAccess {
    /// Every session holding `Read` on its branch.
    #[default]
    BranchRead,
    /// Only the record's owner: an action declaring that it reads or writes
    /// the record. No session reads one, whatever rights it holds.
    Owned,
}

/// [`RecordAccess::BranchRead`] as the type a record's readers are checked
/// against.
pub enum BranchRead {}

/// [`RecordAccess::Owned`] as the type a record's readers are checked
/// against.
pub enum Owned {}

/// Action `A` may read record `R`, whose [`WorthRecord::Access`] implements
/// this: any action where a branch read suffices, and only one that
/// [`Reads`] the record where it is owned.
// v2-guard: law-trait
pub trait AdmitsReader<A: ?Sized, R: ?Sized> {}

impl<A: ?Sized, R: ?Sized> AdmitsReader<A, R> for BranchRead {}
impl<A: Reads<R> + ?Sized, R: ?Sized> AdmitsReader<A, R> for Owned {}

/// Whether a keyed home record requires an explicit expiry timestamp at write time.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RecordExpiry {
    /// Permanent home record written without an expiry timestamp.
    #[default]
    Permanent,
    /// Expiring home record requiring an explicit expiry at write time, swept
    /// by the Maintenance lane after expiry.
    Expiring { default_ttl_secs: Option<u64> },
}

/// [`RecordExpiry::Permanent`] as the marker type for non-expiring records.
pub enum Permanent {}

/// [`RecordExpiry::Expiring`] as the marker type for declared expiring records.
pub enum Expiring {}

/// Which write plane owns a keyed record: declared actions (`Draft`) or
/// home governance (`Home::govern`), never both.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RecordWriter {
    /// Written by declared actions through `Draft` (never `Home::govern`).
    #[default]
    Action,
    /// Written by home governance through `Home::govern` (never ordinary actions).
    Governance,
}

/// [`RecordWriter::Action`] as the marker type for action-written records.
pub enum ActionWritten {}

/// [`RecordWriter::Governance`] as the marker type for governance-written records.
pub enum GovernanceWritten {}

/// The declaration of one record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecordDecl {
    name: &'static str,
    version: u16,
    placement: RecordPlacement,
    access: RecordAccess,
    expiry: RecordExpiry,
    writer: RecordWriter,
    fields: &'static [FieldDecl],
    indexes: &'static [IndexDecl],
}

impl RecordDecl {
    pub const fn aspect(name: &'static str, version: u16, of: &'static str) -> Self {
        Self {
            name,
            version,
            placement: RecordPlacement::Aspect { of },
            access: RecordAccess::BranchRead,
            expiry: RecordExpiry::Permanent,
            writer: RecordWriter::Action,
            fields: &[],
            indexes: &[],
        }
    }

    pub const fn keyed(
        name: &'static str,
        version: u16,
        scope: RowScope,
        key: &'static [u16],
    ) -> Self {
        Self {
            name,
            version,
            placement: RecordPlacement::Keyed { scope, key },
            access: RecordAccess::BranchRead,
            expiry: RecordExpiry::Permanent,
            writer: RecordWriter::Action,
            fields: &[],
            indexes: &[],
        }
    }

    /// Written by home governance (`Home::govern`), never ordinary actions.
    pub const fn governed(self) -> Self {
        Self {
            writer: RecordWriter::Governance,
            ..self
        }
    }

    pub const fn writer(&self) -> RecordWriter {
        self.writer
    }

    /// Only the actions declaring the record read it.
    pub const fn owned(self) -> Self {
        Self {
            access: RecordAccess::Owned,
            ..self
        }
    }

    /// Marks this keyed record as expiring (requiring an explicit expiry at write time).
    pub const fn expiring(self) -> Self {
        Self {
            expiry: RecordExpiry::Expiring {
                default_ttl_secs: None,
            },
            ..self
        }
    }

    /// Marks this keyed record as expiring with a declared default TTL in seconds.
    pub const fn ttl_secs(self, secs: u64) -> Self {
        Self {
            expiry: RecordExpiry::Expiring {
                default_ttl_secs: Some(secs),
            },
            ..self
        }
    }

    pub const fn access(&self) -> RecordAccess {
        self.access
    }

    pub const fn expiry(&self) -> RecordExpiry {
        self.expiry
    }

    pub const fn fields(self, fields: &'static [FieldDecl]) -> Self {
        Self { fields, ..self }
    }

    /// Indexes declared on the record's own fields.
    pub const fn indexes(self, indexes: &'static [IndexDecl]) -> Self {
        Self { indexes, ..self }
    }

    pub const fn index_decls(&self) -> &'static [IndexDecl] {
        self.indexes
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn version(&self) -> u16 {
        self.version
    }

    pub const fn placement(&self) -> RecordPlacement {
        self.placement
    }

    /// The table a keyed record's rows live in, derived from its persisted
    /// name. An aspect record has none of its own: its rows live on its
    /// entity's table.
    pub fn table(&self) -> worth_id::TableId {
        worth_id::TableId::new(worth_id::name_id("record", self.name))
    }

    pub const fn field_decls(&self) -> &'static [FieldDecl] {
        self.fields
    }

    pub fn schema(&self) -> Result<SchemaDescriptor, Error> {
        lower(self.name, self.version, self.fields)
    }
}

/// A record type.
// v2-guard: law-trait
pub trait WorthRecord: WorthRow {
    const RECORD: RecordDecl;
    /// Typed lookup key of a keyed record (`()` for an aspect).
    type Key;
    /// [`BranchRead`] or [`Owned`], as [`RecordDecl::access`] states.
    type Access;
    /// [`Permanent`] or [`Expiring`], as [`RecordDecl::expiry`] states.
    type Expiry;
    /// [`ActionWritten`] or [`GovernanceWritten`], as [`RecordDecl::writer`] states.
    type Writer;
    #[doc(hidden)]
    fn encode_record_key(key: &Self::Key) -> Result<Vec<worth_value::Value>, Error>;
}

mod platform {
    // v2-guard: law-trait
    pub trait Eligible {}
    impl Eligible for crate::decl::JobRun {}
}

/// Only the platform's permanent, owned ledger can receive a host grant.
// v2-guard: law-trait
pub trait PlatformRecord:
    WorthRecord<Expiry = Permanent, Access = Owned, Writer = GovernanceWritten> + platform::Eligible
{
}
impl PlatformRecord for crate::decl::JobRun {}

/// A record that is an aspect of [`WorthAspect::Of`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an aspect of this entity",
    note = "declare it with #[derive(WorthRecord)] #[worth(name = \"...\", aspect_of = TheEntity)]"
)]
// v2-guard: law-trait
pub trait WorthAspect: WorthRecord {
    type Of: WorthEntity;
}
