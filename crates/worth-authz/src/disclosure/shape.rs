//! How each field of a row is disclosed.

pub use crate::kernel::FieldPolicy;

/// The disclosure policy of every field of one kind of row, in column order.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct RowShape {
    fields: Vec<FieldPolicy>,
}

impl RowShape {
    pub fn new(fields: impl IntoIterator<Item = FieldPolicy>) -> Self {
        Self {
            fields: fields.into_iter().collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.fields.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    pub fn policy(&self, field: usize) -> Option<FieldPolicy> {
        self.fields.get(field).copied()
    }

    pub(crate) fn policies(&self) -> &[FieldPolicy] {
        &self.fields
    }
}
