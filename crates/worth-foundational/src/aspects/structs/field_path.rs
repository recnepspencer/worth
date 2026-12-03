use super::FieldKey;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

/// An ordered field path. Paths are cloned into locators, masks and
/// canonical entries on every operation, so a one-field path holds its key
/// inline and a deeper path shares one immutable component slice; either way
/// a clone allocates nothing. Equality, ordering, hashing, `Debug` and the
/// serialized form are exactly those of the component sequence.
#[derive(Clone)]
pub struct CanonicalFieldPath(PathComponents);

#[derive(Clone)]
enum PathComponents {
    Single(FieldKey),
    Nested(Arc<[FieldKey]>),
}

impl CanonicalFieldPath {
    pub fn new(fields: impl IntoIterator<Item = FieldKey>) -> Option<Self> {
        let mut fields = fields.into_iter();
        let first = fields.next()?;
        let Some(second) = fields.next() else {
            return Some(Self::single(first));
        };
        let nested = [first, second]
            .into_iter()
            .chain(fields)
            .collect::<Vec<_>>();
        Some(Self(PathComponents::Nested(Arc::from(nested))))
    }

    pub fn single(field: FieldKey) -> Self {
        Self(PathComponents::Single(field))
    }

    pub fn fields(&self) -> &[FieldKey] {
        match &self.0 {
            PathComponents::Single(field) => std::slice::from_ref(field),
            PathComponents::Nested(fields) => fields,
        }
    }

    /// The component slice allocation (none for a one-field path) plus each
    /// component key's text.
    pub fn owned_allocation_capacity_bytes(&self) -> usize {
        let components = match &self.0 {
            PathComponents::Single(_) => 0,
            PathComponents::Nested(fields) => {
                crate::aspects::allocation_visitor::arc_slice_allocation_bytes::<FieldKey>(
                    fields.len(),
                )
            }
        };
        components.saturating_add(
            self.fields()
                .iter()
                .map(FieldKey::owned_allocation_capacity_bytes)
                .sum(),
        )
    }
}

impl std::fmt::Debug for CanonicalFieldPath {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("CanonicalFieldPath")
            .field(&self.fields())
            .finish()
    }
}

impl PartialEq for CanonicalFieldPath {
    fn eq(&self, other: &Self) -> bool {
        self.fields() == other.fields()
    }
}

impl Eq for CanonicalFieldPath {}

impl PartialOrd for CanonicalFieldPath {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for CanonicalFieldPath {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.fields().cmp(other.fields())
    }
}

impl std::hash::Hash for CanonicalFieldPath {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.fields().hash(state);
    }
}

impl Serialize for CanonicalFieldPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_struct("CanonicalFieldPath", self.fields())
    }
}

/// The wire spelling: a newtype over the component sequence. Emptiness is
/// refused by the owners that require a path, not by this decoding.
#[derive(Deserialize)]
#[serde(rename = "CanonicalFieldPath")]
struct CanonicalFieldPathWire(Vec<FieldKey>);

impl<'de> Deserialize<'de> for CanonicalFieldPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let CanonicalFieldPathWire(fields) = CanonicalFieldPathWire::deserialize(deserializer)?;
        Ok(match <[FieldKey; 1]>::try_from(fields) {
            Ok([field]) => Self::single(field),
            Err(fields) => Self(PathComponents::Nested(Arc::from(fields))),
        })
    }
}

#[cfg(test)]
#[path = "field_path_tests.rs"]
mod tests;
