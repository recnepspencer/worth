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

    pub fn intersects(&self, other: &Self) -> bool {
        let (left, right) = self.comparable(*other);
        let below = zip_axes(left.min, right.max, |low, high| low <= high);
        let above = zip_axes(right.min, left.max, |low, high| low <= high);
        below.into_iter().chain(above).all(|overlaps| overlaps)
    }

    /// The smallest box holding both.
    pub fn union(&self, other: &Self) -> Self {
        let (left, right) = self.comparable(*other);
        Self {
            min: zip_axes(left.min, right.min, i64::min),
            max: zip_axes(left.max, right.max, i64::max),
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

    /// The Morton code of the cell holding the minimum corner at `level`.
    fn cell(&self, level: u8) -> u64 {
        let axes = if level > TOP_LEVEL {
            // Interleave 21 cell bits per axis at the box’s own scale.
            // Higher bits can alias. Summary and entry checks always use
            // full bin ranges. Points use the leading bits for locality.
            let shift = if level == TOP_LEVEL + 1 {
                32
            } else {
                ((level - TOP_LEVEL - 1) * 8).min(32)
            };
            self.min.map(|x| x.cast_unsigned() >> shift)
        } else {
            let shift = CELL_SHIFT + u32::from(level);
            self.min.map(|x| (x + OFFSET).cast_unsigned() >> shift)
        };
        (0_usize..21).fold(0, |code, bit| {
            code | axes
                .iter()
                .zip(0_usize..)
                .fold(0, |bits, (axis_cell, axis)| {
                    bits | ((axis_cell >> bit) & 1) << (3 * bit + axis)
                })
        })
    }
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
    cell: u64,
    id: Id,
}

impl<Id> GridKey<Id> {
    /// A key decoded from a page.
    pub const fn from_parts(level: u8, cell: u64, id: Id) -> Self {
        Self { level, cell, id }
    }

    /// Levels 0–21 use integer units, levels 22 and up use binary64 bins.
    pub const fn level(&self) -> u8 {
        self.level
    }

    /// The Morton code of the cell holding the box's minimum corner.
    pub const fn cell(&self) -> u64 {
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

    /// Check a particular posting by key, including the full box because
    /// different boxes for an identity can occupy the same Morton cell.
    pub fn contains(&self, id: Id, aabb: &Aabb) -> Result<bool, N::Error> {
        Ok(self
            .tree
            .get(&Self::key(id, aabb))?
            .is_some_and(|v| *v == *aabb))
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
