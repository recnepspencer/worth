use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use worth_foundational::facade::AspectValue;

use crate::aspect_wire::aspect_value_canonical_codec::writing::with_encoded_aspect_value;
use crate::storage::data::authoritative_field_comparison_key::AuthoritativeFieldComparisonKey;

/// Immutable-generation entries. Cloning shares tree paths and row payloads;
/// changing a bucket copies only its search paths, never unrelated payloads.
/// Serialization remains the ordered map of ordered sequences used by indexes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DerivedIndexEntryMap<K: Ord + Clone, R: Clone>(
    im::OrdMap<SharedIndexKey<K>, DerivedIndexRows<R>>,
);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(transparent)]
#[serde(transparent)]
struct SharedIndexKey<K>(Arc<K>);

impl<K> Borrow<K> for SharedIndexKey<K> {
    fn borrow(&self) -> &K {
        &self.0
    }
}

impl Borrow<[u8]> for SharedIndexKey<AuthoritativeFieldComparisonKey> {
    fn borrow(&self) -> &[u8] {
        self.0.canonical_value_bytes()
    }
}

impl<R: Clone> DerivedIndexEntryMap<AuthoritativeFieldComparisonKey, R> {
    /// Seek by the same full canonical bytes and order as the retained key.
    pub fn seek_field_value(&self, value: &AspectValue) -> Option<&DerivedIndexRows<R>> {
        with_encoded_aspect_value(value, |key| self.0.get(key))
    }
}

mod row_tree;
use row_tree::{RowIter, RowTree};

#[derive(Debug, Clone)]
pub struct DerivedIndexRows<R>(RowTree<R>);

impl<R: PartialEq> PartialEq for DerivedIndexRows<R> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl<R: Eq> Eq for DerivedIndexRows<R> {}

impl<R: Serialize> Serialize for DerivedIndexRows<R> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de, R: Deserialize<'de>> Deserialize<'de> for DerivedIndexRows<R> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let rows = Vec::<Arc<R>>::deserialize(deserializer)?;
        let len = rows.len();
        let rows = &mut rows.into_iter().map(Ok::<_, std::convert::Infallible>);
        Ok(Self(RowTree::try_from_rows(rows, len).unwrap()))
    }
}

impl<K: Ord + Clone, R: Clone> Default for DerivedIndexEntryMap<K, R> {
    fn default() -> Self {
        Self(im::OrdMap::new())
    }
}

impl<R> Default for DerivedIndexRows<R> {
    fn default() -> Self {
        Self(RowTree::default())
    }
}

impl<K: Ord + Clone, R: Clone> DerivedIndexEntryMap<K, R> {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, key: &K) -> Option<&DerivedIndexRows<R>> {
        self.0.get(key)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.0.contains_key(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &DerivedIndexRows<R>)> {
        self.0.iter().map(|(key, rows)| (key.0.as_ref(), rows))
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.0.keys().map(|key| key.0.as_ref())
    }

    pub fn values(&self) -> impl Iterator<Item = &DerivedIndexRows<R>> {
        self.0.values()
    }
}

impl<R> DerivedIndexRows<R> {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, index: usize) -> Option<&R> {
        self.0.get(index).map(Arc::as_ref)
    }

    pub fn retain_row(&self, index: usize) -> Option<Arc<R>> {
        self.0.get(index).cloned()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &R> + DoubleEndedIterator {
        self.0.iter()
    }

    /// Find a row in one tree descent, allowing comparison to refuse.
    pub fn try_find_by<E>(
        &self,
        compare: impl FnMut(&R) -> Result<std::cmp::Ordering, E>,
    ) -> Result<Option<&R>, E> {
        Ok(self.0.seek(compare)?.ok().map(|(_, row)| row))
    }

    pub fn binary_search_by(
        &self,
        mut compare: impl FnMut(&R) -> std::cmp::Ordering,
    ) -> Result<usize, usize> {
        self.0
            .seek(|row| Ok::<_, std::convert::Infallible>(compare(row)))
            .unwrap()
            .map(|(index, _)| index)
    }
}

impl<K: Ord + Clone, R: Clone> From<BTreeMap<K, Vec<R>>> for DerivedIndexEntryMap<K, R> {
    fn from(entries: BTreeMap<K, Vec<R>>) -> Self {
        Self(
            entries
                .into_iter()
                .map(|(key, rows)| (SharedIndexKey(Arc::new(key)), DerivedIndexRows::from(rows)))
                .collect(),
        )
    }
}

impl<R> From<Vec<R>> for DerivedIndexRows<R> {
    fn from(rows: Vec<R>) -> Self {
        Self::try_collect(rows.into_iter().map(Ok::<_, std::convert::Infallible>)).unwrap()
    }
}

impl<'a, R> IntoIterator for &'a DerivedIndexRows<R> {
    type Item = &'a R;
    type IntoIter = RowIter<'a, R>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

#[cfg(test)]
impl<R> std::ops::Index<usize> for DerivedIndexRows<R> {
    type Output = R;
    fn index(&self, index: usize) -> &R {
        self.get(index).expect("row index in bounds")
    }
}

#[cfg(test)]
impl<R: Clone> std::ops::IndexMut<usize> for DerivedIndexRows<R> {
    fn index_mut(&mut self, index: usize) -> &mut R {
        Arc::make_mut(self.0.row_mut(index))
    }
}

/// Operations used by the Relational owners.
pub trait DerivedIndexEntryMapOwnerPort<K: Ord + Clone, R: Clone>: Sized {
    fn replace(&mut self, key: K, rows: DerivedIndexRows<R>);
    fn remove_index_entries_for_test(&mut self, key: &K);
    fn clear_index_entries_for_test(&mut self);
    fn index_rows_mut_for_test(&mut self, key: &K) -> Option<&mut DerivedIndexRows<R>>;
}

impl<K: Ord + Clone, R: Clone> DerivedIndexEntryMapOwnerPort<K, R> for DerivedIndexEntryMap<K, R> {
    fn replace(&mut self, key: K, rows: DerivedIndexRows<R>) {
        if rows.is_empty() {
            self.0.remove(&key);
        } else {
            self.0.insert(SharedIndexKey(Arc::new(key)), rows);
        }
    }

    fn remove_index_entries_for_test(&mut self, key: &K) {
        self.0.remove(key);
    }

    fn clear_index_entries_for_test(&mut self) {
        self.0.clear();
    }

    fn index_rows_mut_for_test(&mut self, key: &K) -> Option<&mut DerivedIndexRows<R>> {
        self.0.get_mut(key)
    }
}

/// Operations used by the Relational owners.
pub trait DerivedIndexRowsOwnerPort<R>: Sized {
    fn index_row_mut_for_test(&mut self, index: usize) -> &mut R
    where
        R: Clone;
    fn node_bytes() -> usize;
    fn try_collect<E>(rows: impl ExactSizeIterator<Item = Result<R, E>>) -> Result<Self, E>;
    fn insert(&mut self, index: usize, row: R);
    fn remove(&mut self, index: usize);
}

impl<R> DerivedIndexRowsOwnerPort<R> for DerivedIndexRows<R> {
    fn index_row_mut_for_test(&mut self, index: usize) -> &mut R
    where
        R: Clone,
    {
        Arc::make_mut(self.0.row_mut(index))
    }

    fn node_bytes() -> usize {
        RowTree::<R>::node_bytes()
    }

    fn try_collect<E>(rows: impl ExactSizeIterator<Item = Result<R, E>>) -> Result<Self, E> {
        let len = rows.len();
        RowTree::try_from_rows(&mut rows.map(|row| row.map(Arc::new)), len).map(Self)
    }

    fn insert(&mut self, index: usize, row: R) {
        self.0.insert(index, Arc::new(row));
    }

    fn remove(&mut self, index: usize) {
        self.0.remove(index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_seek_matches_owned_key_across_shared_prefixes_and_storage_sizes() {
        use worth_foundational::facade::InternedString;

        let long = "x".repeat(80);
        let values = ["short".to_owned(), format!("{long}a"), format!("{long}b")]
            .map(|text| AspectValue::String(InternedString::Raw(text)));
        let entries = DerivedIndexEntryMap::from(
            values
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    (
                        AuthoritativeFieldComparisonKey::from_aspect_value(value),
                        vec![index],
                    )
                })
                .collect::<BTreeMap<_, _>>(),
        );
        for (index, value) in values.iter().enumerate() {
            let expected_key = AuthoritativeFieldComparisonKey::from_aspect_value(value);
            assert_eq!(entries.seek_field_value(value), entries.get(&expected_key));
            assert_eq!(
                entries.seek_field_value(value).unwrap().get(0),
                Some(&index)
            );
        }
        let missing = AspectValue::String(InternedString::Raw(format!("{long}c")));
        assert!(entries.seek_field_value(&missing).is_none());
    }

    #[test]
    fn persistent_entries_preserve_canonical_map_sequence_wire_shape() {
        let legacy = BTreeMap::from([(2_u64, vec![3_u64, 5]), (7, vec![11])]);
        let persistent = DerivedIndexEntryMap::from(legacy.clone());
        let legacy_bytes = rmp_serde::to_vec_named(&legacy).unwrap();
        let persistent_bytes = rmp_serde::to_vec_named(&persistent).unwrap();
        assert_eq!(persistent_bytes, legacy_bytes);
        let restored: DerivedIndexEntryMap<u64, u64> =
            rmp_serde::from_slice(&legacy_bytes).unwrap();
        assert_eq!(restored, persistent);
    }
}
