use worth_id::SchemaAspectId;
use worth_value::Value;

/// What a producer returns.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DerivedOutput {
    /// Stored as the output aspect's fields.
    Inline(Vec<Value>),
    /// Stored in the home's blob store; the output aspect holds one `Blob` field.
    Blob(Vec<u8>),
    /// No row: the output aspect is removed (a projection whose inputs are
    /// incomplete).
    Absent,
}

/// Ordering is schema data, shared by evaluation and checkpoint admission.
#[derive(Clone, Copy)]
pub enum Order {
    Unranked,
    Index(SchemaAspectId),
    Ranked {
        field: SchemaAspectId,
        owner: SchemaAspectId,
        stage: u16,
    },
}
