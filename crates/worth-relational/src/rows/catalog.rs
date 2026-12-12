//! Persistent branch-id directory. A Patricia tree splits at the most
//! significant differing bit. Paths strictly decrease in bit number
//! (at most 64 hops), and a new publication shares every untouched side.
//! Branch descriptors and grant partitions both borrow values in place.

use std::sync::Arc;
use worth_id::BranchId;

#[derive(Clone)]
pub(crate) struct BranchCatalog<V>(Option<Arc<Node<V>>>);

enum Node<V> {
    Leaf(BranchId, Arc<V>),
    Split {
        prefix: u64,
        bit: u64,
        low: Arc<Self>,
        high: Arc<Self>,
    },
}

impl<V> Default for BranchCatalog<V> {
    fn default() -> Self {
        Self(None)
    }
}

impl<V> FromIterator<(BranchId, V)> for BranchCatalog<V> {
    fn from_iter<T: IntoIterator<Item = (BranchId, V)>>(iter: T) -> Self {
        let mut tree = Self::default();
        for (id, value) in iter {
            tree.insert(id, value);
        }
        tree
    }
}

impl<V> BranchCatalog<V> {
    pub(crate) fn get(&self, id: &BranchId) -> Option<&V> {
        let mut node = self.0.as_deref()?;
        loop {
            match node {
                Node::Leaf(key, value) => return (key == id).then_some(value),
                Node::Split { bit, low, high, .. } => {
                    node = if id.get() & bit == 0 { low } else { high }
                }
            }
        }
    }

    pub(crate) fn contains_key(&self, id: &BranchId) -> bool {
        self.get(id).is_some()
    }

    pub(crate) fn insert(&mut self, id: BranchId, value: V) {
        self.0 = Some(match &self.0 {
            Some(node) => node.insert(id, value),
            None => Arc::new(Node::Leaf(id, Arc::new(value))),
        });
    }

    pub(crate) fn remove(&mut self, id: &BranchId) {
        self.0 = self.0.as_ref().and_then(|node| node.remove(*id));
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&BranchId, &V)> {
        let mut stack: Vec<_> = self.0.as_deref().into_iter().collect();
        std::iter::from_fn(move || loop {
            match stack.pop()? {
                Node::Leaf(key, value) => return Some((key, value.as_ref())),
                Node::Split { low, high, .. } => {
                    stack.push(high);
                    stack.push(low);
                }
            }
        })
    }
    pub(crate) fn keys(&self) -> impl Iterator<Item = &BranchId> {
        self.iter().map(|(key, _)| key)
    }
    pub(crate) fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }
}

impl<V> Node<V> {
    fn insert(self: &Arc<Self>, id: BranchId, value: V) -> Arc<Self> {
        let key = id.get();
        let other = match self.as_ref() {
            Self::Leaf(old, _) if *old == id => return Arc::new(Self::Leaf(id, Arc::new(value))),
            Self::Leaf(old, _) => old.get(),
            Self::Split {
                prefix,
                bit,
                low,
                high,
            } => {
                if key & !(bit | (bit - 1)) == *prefix {
                    let (low, high) = if key & bit == 0 {
                        (low.insert(id, value), high.clone())
                    } else {
                        (low.clone(), high.insert(id, value))
                    };
                    return Arc::new(Self::Split {
                        prefix: *prefix,
                        bit: *bit,
                        low,
                        high,
                    });
                }
                *prefix
            }
        };
        let bit = 1u64 << (63 - (key ^ other).leading_zeros());
        let prefix = key & !(bit | (bit - 1));
        let leaf = Arc::new(Self::Leaf(id, Arc::new(value)));
        let (low, high) = if key & bit == 0 {
            (leaf, self.clone())
        } else {
            (self.clone(), leaf)
        };
        Arc::new(Self::Split {
            prefix,
            bit,
            low,
            high,
        })
    }

    fn remove(self: &Arc<Self>, id: BranchId) -> Option<Arc<Self>> {
        let (prefix, bit, low, high) = match self.as_ref() {
            Self::Leaf(key, _) => return (*key != id).then(|| self.clone()),
            Self::Split {
                prefix,
                bit,
                low,
                high,
            } => (prefix, bit, low, high),
        };
        let (low, high) = if id.get() & bit == 0 {
            let Some(left) = low.remove(id) else {
                return Some(high.clone());
            };
            (left, high.clone())
        } else {
            let Some(right) = high.remove(id) else {
                return Some(low.clone());
            };
            (low.clone(), right)
        };
        Some(Arc::new(Self::Split {
            prefix: *prefix,
            bit: *bit,
            low,
            high,
        }))
    }
}
