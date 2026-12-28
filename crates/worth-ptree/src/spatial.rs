//! A hierarchical-grid spatial index: each box is keyed by the coarsest-fit
//! grid level and the Morton code of its cell there, so a giant face sits on
//! its own level and never widens the bounds of the small boxes beside it.

mod coordinates;

use crate::edit::Edit;
use crate::error::Error;
use crate::store::{HeapNodeStore, NodeStore};
use crate::summary::Summary;
use crate::tree::PTree;

/// Integer coordinates lie in `-2^30 .. 2^30`.
const OFFSET: i64 = 1 << 30;
/// A level-0 cell is `2^10` units wide; level `L` cells are `2^(10 + L)`.
const CELL_SHIFT: u32 = 10;
const TOP_LEVEL: u8 = 21;

/// An axis-aligned box in integer coordinates, corners inclusive.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Aabb {
    min: [i64; 3],
    max: [i64; 3],
}

impl Aabb {
    pub fn new(min: [i64; 3], max: [i64; 3]) -> Result<Self, Error> {
        Self { min, max }.validate()?;
        if zip_axes(min, max, |low, high| low > high).contains(&true) {
            return Err(Error::InvertedBox);
        }
        Ok(Self { min, max })
    }

    pub const fn min(&self) -> [i64; 3] {
        self.min
    }

    pub const fn max(&self) -> [i64; 3] {
        self.max
    }

    /// Whether the boxes touch. Both must use one encoding: an index refuses
    /// a box in the other, since integers and bins have no common order.
    pub fn intersects(&self, other: &Self) -> bool {
        worth_id::closed_extents_meet((&self.min, &self.max), (&other.min, &other.max))
    }

    /// The smallest box holding both, of one encoding.
    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: zip_axes(self.min, other.min, i64::min),
            max: zip_axes(self.max, other.max, i64::max),
        }
    }

    /// The coarsest-fit level: the first whose cells are at least as wide as
    /// the box on every axis.
    fn level(&self) -> u8 {
        let extent = zip_axes(self.max, self.min, i64::abs_diff)
            .into_iter()
            .max()
            .unwrap_or(0);
        if self.quantized() {
            return Self::bin_level(extent);
        }
        (0..TOP_LEVEL)
            .find(|&level| extent <= 1u64 << (CELL_SHIFT + u32::from(level)))
            .unwrap_or(TOP_LEVEL)
    }

    /// Keep the scale-specific 21-bit cell first. Break ties with the
    /// remaining 32 bits of each binary64 bin, before comparing identities.
    fn cell(&self, level: u8) -> [u64; 3] {
        if level <= TOP_LEVEL {
            let shift = CELL_SHIFT + u32::from(level);
            let axes = self.min.map(|x| (x + OFFSET).cast_unsigned() >> shift);
            return [morton(axes), 0, 0];
        }
        let shift = if level == TOP_LEVEL + 1 {
            32
        } else {
            ((level - TOP_LEVEL - 1) * 8).min(32)
        };
        let ranks = self.min.map(i64::cast_unsigned);
        let low = (1_u64 << shift) - 1;
        // Remove the slice used by the prefix, preserving the order of
        // the bits above and below it. Points have no bits above it.
        let rest = ranks.map(|x| ((x >> 21) & !low) | (x & low));
        [
            morton(ranks.map(|x| x >> shift)),
            morton(rest.map(|x| x >> 21)),
            morton(rest),
        ]
    }
}

/// Interleave the low 21 bits of each axis, x in the least significant bit.
fn morton([x, y, z]: [u64; 3]) -> u64 {
    fn spread(mut n: u64) -> u64 {
        n &= 0x1f_ffff;
        n = (n | n << 32) & 0x001f_0000_0000_ffff;
        n = (n | n << 16) & 0x001f_0000_ff00_00ff;
        n = (n | n << 8) & 0x100f_00f0_0f00_f00f;
        n = (n | n << 4) & 0x10c3_0c30_c30c_30c3;
        (n | n << 2) & 0x1249_2492_4924_9249
    }
    spread(x) | spread(y) << 1 | spread(z) << 2
}

/// `combine` applied axis by axis to two corners.
fn zip_axes<T>(left: [i64; 3], right: [i64; 3], combine: impl Fn(i64, i64) -> T) -> [T; 3] {
    let [left_x, left_y, left_z] = left;
    let [right_x, right_y, right_z] = right;
    [
        combine(left_x, right_x),
        combine(left_y, right_y),
        combine(left_z, right_z),
    ]
}

/// Where a box sits in the grid: level, then cell, then identity.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct GridKey<Id> {
    level: u8,
    cell: [u64; 3],
    id: Id,
}

impl<Id> GridKey<Id> {
    /// A key decoded from a page.
    pub const fn from_parts(level: u8, cell: [u64; 3], id: Id) -> Self {
        Self { level, cell, id }
    }

    /// Levels 0–21 use integer units, levels 22 and up use binary64 bins.
    pub const fn level(&self) -> u8 {
        self.level
    }

    /// The Morton code of the cell holding the box's minimum corner.
    pub const fn cell(&self) -> [u64; 3] {
        self.cell
    }

    pub fn id(&self) -> &Id {
        &self.id
    }
}

/// How many boxes a subtree holds and the box bounding all of them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BoxSummary {
    count: u64,
    bounds: Option<Aabb>,
}

impl BoxSummary {
    /// A summary decoded from a page: `count` boxes inside `bounds`.
    pub const fn new(count: u64, bounds: Option<Aabb>) -> Self {
        Self { count, bounds }
    }

    pub const fn count(&self) -> u64 {
        self.count
    }

    pub const fn bounds(&self) -> Option<Aabb> {
        self.bounds
    }
}

impl<Id> Summary<GridKey<Id>, Aabb> for BoxSummary {
    fn empty() -> Self {
        Self::default()
    }

    fn entry(_: &GridKey<Id>, value: &Aabb) -> Self {
        Self {
            count: 1,
            bounds: Some(*value),
        }
    }

    fn combine(&self, right: &Self) -> Self {
        let bounds = match (self.bounds, right.bounds) {
            (Some(left), Some(right)) => Some(left.union(&right)),
            (left, right) => left.or(right),
        };
        Self {
            count: self.count.saturating_add(right.count),
            bounds,
        }
    }
}

/// A validated spatial replacement or a removal identified by its old box.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SpatialEdit<Id> {
    Put(Id, Aabb),
    Remove(Id, Aabb),
}

/// Work performed by one spatial lookup before source-row refinement.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
// v2-guard: plain-data
pub struct SpatialStats {
    pub nodes: usize,
    pub leaf_entries: usize,
    pub candidates: usize,
}

/// Boxes by identity, found by overlap.
#[derive(Clone, Debug)]
pub struct SpatialIndex<Id, N = HeapNodeStore>
where
    N: NodeStore<GridKey<Id>, Aabb, BoxSummary>,
{
    tree: PTree<GridKey<Id>, Aabb, BoxSummary, N>,
}

impl<Id, N> SpatialIndex<Id, N>
where
    Id: Ord + Clone,
    N: NodeStore<GridKey<Id>, Aabb, BoxSummary> + Clone,
{
    pub fn new(store: N) -> Self {
        Self::from_tree(PTree::new(store))
    }

    /// The index whose boxes `tree` holds, such as one reopened with
    /// [`PTree::from_cold_root`].
    pub fn from_tree(tree: PTree<GridKey<Id>, Aabb, BoxSummary, N>) -> Self {
        Self { tree }
    }

    /// The tree underneath, for its summary, height and root handle.
    pub fn tree(&self) -> &PTree<GridKey<Id>, Aabb, BoxSummary, N> {
        &self.tree
    }

    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }

    fn key(id: Id, aabb: &Aabb) -> GridKey<Id> {
        let level = aabb.level();
        GridKey {
            level,
            cell: aabb.cell(level),
            id,
        }
    }

    /// The index with `id` placed at `aabb`. A box is removed by the same
    /// identity and box.
    pub fn insert(&self, id: Id, aabb: Aabb) -> Result<Self, N::Error> {
        self.edit_batch([SpatialEdit::Put(id, aabb)])
    }

    pub fn remove(&self, id: Id, aabb: &Aabb) -> Result<Self, N::Error> {
        self.edit_batch([SpatialEdit::Remove(id, *aabb)])
    }

    /// Apply in order. Remove the old box before placing a moved box so
    /// the new bounds win even when both boxes occupy the same grid key.
    pub fn edit_batch(
        &self,
        edits: impl IntoIterator<Item = SpatialEdit<Id>>,
    ) -> Result<Self, N::Error> {
        let edits = edits.into_iter().map(|edit| match edit {
            SpatialEdit::Put(id, aabb) => Edit::Put(Self::key(id, &aabb), aabb),
            SpatialEdit::Remove(id, aabb) => Edit::Remove(Self::key(id, &aabb)),
        });
        self.tree.edit_batch(edits).map(Self::from_tree)
    }

    /// The index with its unpersisted nodes persisted; see [`PTree::flush`].
    pub fn flush(&self) -> Result<Self, N::Error> {
        self.tree.flush().map(Self::from_tree)
    }

    /// Calls `each` for every box overlapping `query`, entering only
    /// subtrees whose bounds overlap it. Returns the nodes entered.
    pub fn query(&self, query: &Aabb, each: impl FnMut(&Id, &Aabb)) -> Result<usize, N::Error> {
        self.query_with_stats(query, each).map(|stats| stats.nodes)
    }

    /// Count both entries tested in surviving leaves and raw candidates
    /// delivered to the caller before disclosure or exact refinement.
    pub fn query_with_stats(
        &self,
        query: &Aabb,
        mut each: impl FnMut(&Id, &Aabb),
    ) -> Result<SpatialStats, N::Error> {
        let mut stats = SpatialStats::default();
        stats.nodes = self.tree.visit(
            ..,
            |summary| {
                summary
                    .bounds
                    .is_some_and(|bounds| bounds.intersects(query))
            },
            |key, aabb| {
                stats.leaf_entries += 1;
                if aabb.intersects(query) {
                    stats.candidates += 1;
                    each(&key.id, aabb);
                }
            },
        )?;
        Ok(stats)
    }
}
