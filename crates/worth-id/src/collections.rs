//! Sequences whose shape is part of their type.

use crate::Error;

/// A sequence with at least one element.
///
/// The first element is held apart from the rest, so a `NonEmpty` without a
/// first element cannot be represented. Ordering and equality match the
/// element sequence's lexicographic order.
#[derive(Clone, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NonEmpty<T> {
    head: T,
    tail: Vec<T>,
}

impl<T> NonEmpty<T> {
    pub fn new(first: T, rest: Vec<T>) -> Self {
        Self {
            head: first,
            tail: rest,
        }
    }

    pub fn try_from_vec(items: Vec<T>) -> Result<Self, Error> {
        let mut items = items.into_iter();
        match items.next() {
            Some(head) => Ok(Self {
                head,
                tail: items.collect(),
            }),
            None => Err(Error::Empty),
        }
    }

    pub fn first(&self) -> &T {
        &self.head
    }

    pub fn last(&self) -> &T {
        self.tail.last().unwrap_or(&self.head)
    }

    /// Always at least one.
    #[allow(clippy::len_without_is_empty, reason = "a NonEmpty is never empty")]
    pub fn len(&self) -> usize {
        self.tail.len() + 1
    }

    /// The first element and the (possibly empty) rest, in sequence order.
    pub fn split_first(&self) -> (&T, &[T]) {
        (&self.head, &self.tail)
    }

    pub fn push(&mut self, item: T) {
        self.tail.push(item);
    }

    pub fn into_vec(self) -> Vec<T> {
        let mut items = Vec::with_capacity(self.tail.len() + 1);
        items.push(self.head);
        items.extend(self.tail);
        items
    }

    pub fn iter(&self) -> NonEmptyIter<'_, T> {
        std::iter::once(&self.head).chain(self.tail.iter())
    }
}

/// Borrowing iterator over a [`NonEmpty`] in sequence order.
pub type NonEmptyIter<'a, T> = std::iter::Chain<std::iter::Once<&'a T>, std::slice::Iter<'a, T>>;

impl<T: std::fmt::Debug> std::fmt::Debug for NonEmpty<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("NonEmpty")
            .field(&DebugSequence(self))
            .finish()
    }
}

/// Renders the elements as one list, as the sequence they denote.
struct DebugSequence<'a, T>(&'a NonEmpty<T>);

impl<T: std::fmt::Debug> std::fmt::Debug for DebugSequence<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.iter()).finish()
    }
}

impl<'a, T> IntoIterator for &'a NonEmpty<T> {
    type Item = &'a T;
    type IntoIter = NonEmptyIter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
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
        match items
            .windows(2)
            .position(|pair| matches!(pair, [earlier, later] if earlier >= later))
        {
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
