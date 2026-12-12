//! Compressed radix index over a page's generation and slot. A path visits
//! at most 32 nibbles. Only branching prefixes allocate, with at most 16
//! packed children each. Deletion collapses the last fork straight away.

use super::PageRef;

#[derive(Default)]
pub(super) enum Index<V> {
    #[default]
    Empty,
    Leaf(PageRef, V),
    Fork {
        prefix: u128,
        shift: u32,
        mask: u16,
        children: Vec<Self>,
    },
}

fn key(page: PageRef) -> u128 {
    (u128::from(page.generation()) << 64) | u128::from(page.slot())
}

fn digit(key: u128, shift: u32) -> u16 {
    1 << ((key >> shift) & 15)
}

fn position(mask: u16, bit: u16) -> usize {
    worth_id::u32_to_usize((mask & (bit - 1)).count_ones())
}

impl<V> Index<V> {
    #[inline]
    pub(super) fn get_mut(&mut self, page: PageRef) -> Option<&mut V> {
        let mut current = self;
        loop {
            match current {
                Self::Empty => return None,
                Self::Leaf(found, entry) => return (*found == page).then_some(entry),
                Self::Fork {
                    shift,
                    mask,
                    children,
                    ..
                } => {
                    // Extract just the relevant word on the hot path.
                    let word = if *shift < 64 {
                        page.slot()
                    } else {
                        page.generation()
                    };
                    let nibble =
                        usize::try_from(word.wrapping_shr(*shift) & 15).unwrap_or_default();
                    let bit = 1 << nibble;
                    if *mask & bit == 0 {
                        return None;
                    }
                    // Dense runs of neighbouring slots need no population count.
                    let at = if *mask & (bit - 1) == bit - 1 {
                        nibble
                    } else {
                        position(*mask, bit)
                    };
                    current = children.get_mut(at)?;
                }
            }
        }
    }

    /// Called only after a miss under the same lock.
    pub(super) fn insert(&mut self, page: PageRef, entry: V) {
        let prefix = match self {
            Self::Empty => {
                *self = Self::Leaf(page, entry);
                return;
            }
            Self::Leaf(other, _) => key(*other),
            Self::Fork {
                prefix,
                shift,
                mask,
                children,
            } => {
                if (key(page) ^ *prefix) >> *shift < 16 {
                    let bit = digit(key(page), *shift);
                    let at = position(*mask, bit);
                    if *mask & bit == 0 {
                        children.insert(at, Self::Leaf(page, entry));
                        *mask |= bit;
                    } else if let Some(child) = children.get_mut(at) {
                        child.insert(page, entry);
                    }
                    return;
                }
                *prefix
            }
        };
        // Split at the highest differing digit, skipping equal prefixes.
        let shift = (127 - (key(page) ^ prefix).leading_zeros()) & !3;
        let old = digit(prefix, shift);
        let new = digit(key(page), shift);
        let subtree = std::mem::take(self);
        let leaf = Self::Leaf(page, entry);
        let children = if old < new {
            vec![subtree, leaf]
        } else {
            vec![leaf, subtree]
        };
        *self = Self::Fork {
            prefix: prefix & (!15_u128 << shift),
            shift,
            mask: old | new,
            children,
        };
    }

    pub(super) fn remove(&mut self, page: PageRef) -> Option<V> {
        match self {
            Self::Empty => None,
            Self::Leaf(found, _) if *found != page => None,
            Self::Leaf(..) => {
                let Self::Leaf(_, entry) = std::mem::take(self) else {
                    return None;
                };
                Some(entry)
            }
            Self::Fork {
                shift,
                mask,
                children,
                ..
            } => {
                let bit = digit(key(page), *shift);
                if *mask & bit == 0 {
                    return None;
                }
                let at = position(*mask, bit);
                let child = children.get_mut(at)?;
                let entry = child.remove(page)?;
                if matches!(child, Self::Empty) {
                    children.remove(at);
                    *mask &= !bit;
                    if children.len() == 1 {
                        *self = children.pop()?;
                    }
                }
                Some(entry)
            }
        }
    }

    pub(super) fn for_each(&self, visit: &mut impl FnMut(&V)) {
        match self {
            Self::Empty => {}
            Self::Leaf(_, entry) => visit(entry),
            Self::Fork { children, .. } => {
                for child in children {
                    child.for_each(visit);
                }
            }
        }
    }
}
