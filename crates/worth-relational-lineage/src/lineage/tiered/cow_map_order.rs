//! Ordered lookups and in-place updates over [`CowMap`].

use std::cmp::Ordering;
use std::sync::Arc;

use super::CowMap;

impl<K, V> CowMap<K, V> {
    pub(crate) fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    /// Whether both maps are the same tree, so neither wrote since they forked.
    pub(crate) fn is_same_tree(&self, other: &Self) -> bool {
        match (&self.root, &other.root) {
            (None, None) => true,
            (Some(mine), Some(theirs)) => Arc::ptr_eq(mine, theirs),
            _ => false,
        }
    }

    /// The least entry.
    pub(crate) fn first(&self) -> Option<(&K, &V)> {
        self.iter().next()
    }

    /// The greatest entry.
    pub(crate) fn last(&self) -> Option<(&K, &V)> {
        let mut node = self.root.as_ref()?;
        while let Some(right) = node.right.as_ref() {
            node = right;
        }
        Some((&node.key, node.val.as_ref()))
    }
}

impl<K: Ord, V> CowMap<K, V> {
    /// The greatest entry at or below `key`.
    ///
    /// Complexity: O(log N), one descent.
    pub(crate) fn at_or_below(&self, key: &K) -> Option<(&K, &V)> {
        let mut found = None;
        let mut node = self.root.as_ref();
        while let Some(current) = node {
            node = match current.key.cmp(key) {
                Ordering::Greater => current.left.as_ref(),
                Ordering::Less => {
                    found = Some((&current.key, current.val.as_ref()));
                    current.right.as_ref()
                }
                Ordering::Equal => return Some((&current.key, current.val.as_ref())),
            };
        }
        found
    }
}

impl<K: Ord, V> CowMap<K, V> {
    /// The least entry at or above `key`.
    ///
    /// Complexity: O(log N), one descent.
    pub(crate) fn at_or_above(&self, key: &K) -> Option<(&K, &V)> {
        let mut found = None;
        let mut node = self.root.as_ref();
        while let Some(current) = node {
            node = match current.key.cmp(key) {
                Ordering::Less => current.right.as_ref(),
                Ordering::Greater => {
                    found = Some((&current.key, current.val.as_ref()));
                    current.left.as_ref()
                }
                Ordering::Equal => return Some((&current.key, current.val.as_ref())),
            };
        }
        found
    }
}

impl<K: Ord + Clone, V: Clone> CowMap<K, V> {
    pub(crate) fn discard(&mut self, mut covered: impl FnMut(&K, &V) -> bool) {
        let keys: Vec<_> = self
            .iter()
            .filter(|(k, v)| covered(k, v))
            .map(|(k, _)| k.clone())
            .collect();
        for key in keys {
            self.remove(&key);
        }
    }

    /// The value of `key`, inserting the default when absent and copying a value
    /// another map shares.
    pub(crate) fn get_or_default(&mut self, key: &K) -> &mut V
    where
        V: Default,
    {
        if !self.contains_key(key) {
            self.insert(key.clone(), V::default());
        }
        self.get_mut(key).expect("the key was just inserted")
    }

    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.get_mut_with(key, V::clone)
    }
}

impl<K: Ord + Clone, V> FromIterator<(K, V)> for CowMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        let mut map = Self::new();
        for (key, value) in entries {
            map.insert(key, value);
        }
        map
    }
}
