//! Heap backing owned by a memoized answer, beyond the answer's inline layout.
use std::collections::{BTreeMap, BTreeSet};
use std::mem::{align_of, size_of, size_of_val};
use worth_foundational::allocation_layout::vec_bytes;

/// The additional allocator request bytes retained by a memoized value.
/// The quote must bound the backing throughout retention. Count shared backing
/// per holder. Query counts the value's own Arc
/// allocation, so even an answer with no backing carries a positive charge.
///
/// Strings and vectors charge their capacity. Ordered maps and sets charge
/// an upper bound for tree nodes, including slack, plus the backing owned by
/// their entries.
pub trait MemoFootprint {
    fn owned_retained_bytes(&self) -> usize;
}

macro_rules! inline_footprint {
    ($($value:ty),* $(,)?) => {$(
        impl MemoFootprint for $value {
            fn owned_retained_bytes(&self) -> usize { 0 }
        }
    )*};
}

inline_footprint!(
    (),
    bool,
    char,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    f32,
    f64,
);

impl MemoFootprint for String {
    fn owned_retained_bytes(&self) -> usize {
        vec_bytes::<u8>(self.capacity()).expect("live string layout")
    }
}

impl<T: MemoFootprint> MemoFootprint for Vec<T> {
    fn owned_retained_bytes(&self) -> usize {
        self.iter().fold(
            vec_bytes::<T>(self.capacity()).expect("live vector layout"),
            |bytes, value| bytes.saturating_add(value.owned_retained_bytes()),
        )
    }
}

impl<T: MemoFootprint> MemoFootprint for Option<T> {
    fn owned_retained_bytes(&self) -> usize {
        self.as_ref().map_or(0, MemoFootprint::owned_retained_bytes)
    }
}

impl<T: MemoFootprint + ?Sized> MemoFootprint for Box<T> {
    fn owned_retained_bytes(&self) -> usize {
        size_of_val(self.as_ref()).saturating_add(self.as_ref().owned_retained_bytes())
    }
}

impl<K: MemoFootprint, V: MemoFootprint> MemoFootprint for BTreeMap<K, V> {
    fn owned_retained_bytes(&self) -> usize {
        self.iter()
            .fold(tree_nodes::<K, V>(self.len()), |bytes, (key, value)| {
                bytes
                    .saturating_add(key.owned_retained_bytes())
                    .saturating_add(value.owned_retained_bytes())
            })
    }
}

impl<T: MemoFootprint> MemoFootprint for BTreeSet<T> {
    fn owned_retained_bytes(&self) -> usize {
        self.iter()
            .fold(tree_nodes::<T, ()>(self.len()), |bytes, value| {
                bytes.saturating_add(value.owned_retained_bytes())
            })
    }
}

// Rust's pinned standard library stores up to 11 entries and 12 child
// pointers in a node. Non-root nodes retain at least 5 entries. An empty
// tree may still own its root leaf, so reserve space for a root at any length.
fn tree_nodes<K, V>(len: usize) -> usize {
    const ENTRIES_PER_NODE: usize = 11;
    const MIN_NON_ROOT_ENTRIES: usize = 5;
    const CHILDREN_PER_INTERNAL_NODE: usize = 12;
    let alignment = align_of::<K>()
        .max(align_of::<V>())
        .max(align_of::<usize>());
    let padded = |bytes: usize| {
        bytes
            .checked_next_multiple_of(alignment)
            .unwrap_or(usize::MAX)
    };
    let node = padded(size_of::<K>().saturating_mul(ENTRIES_PER_NODE))
        .saturating_add(padded(size_of::<V>().saturating_mul(ENTRIES_PER_NODE)))
        .saturating_add(padded(size_of::<usize>() + size_of::<u16>() * 2))
        .saturating_add(padded(size_of::<usize>() * CHILDREN_PER_INTERNAL_NODE));
    let nodes = 1 + len.saturating_sub(1) / MIN_NON_ROOT_ENTRIES;
    nodes.saturating_mul(node)
}

macro_rules! tuple_footprint {
    ($($member:tt: $value:ident),+ $(,)?) => {
        impl<$($value: MemoFootprint),+> MemoFootprint for ($($value,)+) {
            fn owned_retained_bytes(&self) -> usize {
                0usize$(.saturating_add(self.$member.owned_retained_bytes()))+
            }
        }
    };
}

tuple_footprint!(0: A);
tuple_footprint!(0: A, 1: B);
tuple_footprint!(0: A, 1: B, 2: C);
tuple_footprint!(0: A, 1: B, 2: C, 3: D);
