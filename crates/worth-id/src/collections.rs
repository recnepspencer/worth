//! Sequences whose shape is part of their type.

use crate::Error;

/// A sequence with at least one element.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NonEmpty<T>(Vec<T>);

impl<T> NonEmpty<T> {
    pub fn new(first: T, rest: Vec<T>) -> Self {
        let mut items = Vec::with_capacity(rest.len() + 1);
        items.push(first);
        items.extend(rest);
        Self(items)
    }

    pub fn try_from_vec(items: Vec<T>) -> Result<Self, Error> {
        if items.is_empty() {
            Err(Error::Empty)
        } else {
            Ok(Self(items))
        }
    }

    pub fn first(&self) -> &T {
        &self.0[0]
    }

    pub fn last(&self) -> &T {
        &self.0[self.0.len() - 1]
    }

    /// Always at least one.
    #[allow(clippy::len_without_is_empty, reason = "a NonEmpty is never empty")]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn as_slice(&self) -> &[T] {
        &self.0
    }

    pub fn push(&mut self, item: T) {
        self.0.push(item);
    }

    pub fn into_vec(self) -> Vec<T> {
        self.0
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.0.iter()
    }
}

impl<'a, T> IntoIterator for &'a NonEmpty<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// A strictly ascending sequence: one representation per set of elements.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CanonicalUniqueVec<T: Ord>(Vec<T>);

impl<T: Ord> Default for CanonicalUniqueVec<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Ord> CanonicalUniqueVec<T> {
    /// Sorts and deduplicates.
    pub fn from_unsorted(mut items: Vec<T>) -> Self {
        items.sort_unstable();
        items.dedup();
        Self(items)
    }

    /// Admits an already canonical sequence, as a decoder must: a duplicate
    /// or out-of-order element is refused rather than repaired, so every
    /// accepted byte string has exactly one meaning.
    pub fn try_from_canonical(items: Vec<T>) -> Result<Self, Error> {
        match items.windows(2).position(|pair| pair[0] >= pair[1]) {
            Some(index) => Err(Error::NotCanonical {
                position: index + 1,
            }),
            None => Ok(Self(items)),
        }
    }

    /// Inserts `item`; returns `false` if it was already present.
    pub fn insert(&mut self, item: T) -> bool {
        match self.0.binary_search(&item) {
            Ok(_) => false,
            Err(index) => {
                self.0.insert(index, item);
                true
            }
        }
    }

    /// Removes `item`; returns `false` if it was absent.
    pub fn remove(&mut self, item: &T) -> bool {
        match self.0.binary_search(item) {
            Ok(index) => {
                self.0.remove(index);
                true
            }
            Err(_) => false,
        }
    }

    pub fn contains(&self, item: &T) -> bool {
        self.0.binary_search(item).is_ok()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn as_slice(&self) -> &[T] {
        &self.0
    }

    pub fn into_vec(self) -> Vec<T> {
        self.0
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.0.iter()
    }
}

impl<'a, T: Ord> IntoIterator for &'a CanonicalUniqueVec<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
