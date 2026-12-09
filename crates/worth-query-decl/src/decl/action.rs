//! Actions: the named, typed writes a program accepts.

use worth_value::SchemaDescriptor;

use crate::row::{lower, FieldDecl};
use crate::Error;

/// The declaration of one action: its typed input and the rows it may write.
/// Writes are authorized per row by the program's `BranchAuthorization`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActionDecl {
    name: &'static str,
    version: u16,
    fields: &'static [FieldDecl],
    writes: &'static [&'static str],
}

impl ActionDecl {
    pub const fn new(name: &'static str, version: u16) -> Self {
        Self {
            name,
            version,
            fields: &[],
            writes: &[],
        }
    }

    pub const fn fields(self, fields: &'static [FieldDecl]) -> Self {
        Self { fields, ..self }
    }

    /// The entities, records and relations the action writes.
    pub const fn writes(self, writes: &'static [&'static str]) -> Self {
        Self { writes, ..self }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn field_decls(&self) -> &'static [FieldDecl] {
        self.fields
    }

    pub const fn written(&self) -> &'static [&'static str] {
        self.writes
    }

    /// The schema of the action's input, which its idempotency receipt
    /// records.
    pub fn input_schema(&self) -> Result<SchemaDescriptor, Error> {
        lower(self.name, self.version, self.fields)
    }
}

/// An action type; its fields are the action's input.
// v2-guard: law-trait
pub trait WorthAction: 'static {
    const ACTION: ActionDecl;
}
