//! Versioned inline metadata for a blob selected by a relational column.
mod wire;

pub use wire::BlobFieldBinding;

pub(crate) fn is_blob_field(record_type: std::any::TypeId) -> bool {
    record_type == std::any::TypeId::of::<BlobField>()
}

impl<S> crate::application_schema::ApplicationSchemaDeclaration<S> {
    #[doc(hidden)]
    pub fn declares_blob_fields(&self) -> bool {
        self.member_provenance()
            .field_bindings()
            .iter()
            .any(|field| is_blob_field(field.value_type()))
    }
}

/// The metadata carried in a relational row. Opening its bytes requires
/// fresh disclosure of the entity and column through the session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlobField {
    object: [u8; 32],
    digest: [u8; 32],
    byte_len: u64,
}

impl BlobField {
    /// SHA-256 digest of the complete blob.
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }

    pub const fn byte_len(&self) -> u64 {
        self.byte_len
    }
}
