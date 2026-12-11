//! Records: aspects attached to an entity, and keyed global or volatile
//! records that have no generational identity.

use worth_authz::RowShape;
use worth_value::SchemaDescriptor;

use super::entity::{RowScope, WorthEntity};
use super::index::IndexDecl;
use crate::row::{lower, row_shape, FieldDecl, WorthRow};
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

/// The declaration of one record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecordDecl {
    name: &'static str,
    version: u16,
    placement: RecordPlacement,
    fields: &'static [FieldDecl],
    indexes: &'static [IndexDecl],
}

impl RecordDecl {
    pub const fn aspect(name: &'static str, version: u16, of: &'static str) -> Self {
        Self {
            name,
            version,
            placement: RecordPlacement::Aspect { of },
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
            fields: &[],
            indexes: &[],
        }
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

    pub fn row_shape(&self) -> RowShape {
        row_shape(self.fields)
    }
}

/// A record type.
// v2-guard: law-trait
pub trait WorthRecord: WorthRow {
    const RECORD: RecordDecl;
}

/// A record that is an aspect of [`WorthAspect::Of`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an aspect of this entity",
    note = "declare it with #[derive(WorthRecord)] #[worth(record = \"...\", aspect_of = TheEntity)]"
)]
// v2-guard: law-trait
pub trait WorthAspect: WorthRecord {
    type Of: WorthEntity;
}
