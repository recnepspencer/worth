//! A hierarchical-grid spatial index: each box is keyed by the coarsest-fit
//! grid level and the Morton code of its cell there, so a giant face sits on
//! its own level and never widens the bounds of the small boxes beside it.

use crate::error::Error;
use crate::store::{HeapNodeStore, NodeStore};
use crate::summary::Summary;
use crate::tree::PTree;

/// Coordinates lie in `-2^30 .. 2^30`.
const OFFSET: i64 = 1 << 30;
/// A level-0 cell is `2^10` units wide; level `L` cells are `2^(10 + L)`.
const CELL_SHIFT: u32 = 10;
const TOP_LEVEL: u32 = 21;

/// An axis-aligned box in integer coordinates, corners inclusive.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Aabb {
    min: [i64; 3],
    max: [i64; 3],
}

impl Aabb {
    pub fn new(min: [i64; 3], max: [i64; 3]) -> Result<Self, Error> {
        for coordinate in min.into_iter().chain(max) {
            if !(-OFFSET..OFFSET).contains(&coordinate) {
                return Err(Error::CoordinateOutOfRange { coordinate });
            }
        }
        if (0..3).any(|axis| min[axis] > max[axis]) {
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
        (0..3).all(|axis| self.min[axis] <= other.max[axis] && other.min[axis] <= self.max[axis])
    }

    /// The smallest box holding both.
    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: [0, 1, 2].map(|axis| self.min[axis].min(other.min[axis])),
            max: [0, 1, 2].map(|axis| self.max[axis].max(other.max[axis])),
        }
    }

    /// The coarsest-fit level: the first whose cells are at least as wide as
    /// the box on every axis.
    fn level(&self) -> u32 {
        let extent = (0..3)
            .map(|axis| self.max[axis].abs_diff(self.min[axis]))
            .max()
            .unwrap_or(0);
        (0..TOP_LEVEL)
            .find(|level| extent <= 1u64 << (CELL_SHIFT + level))
            .unwrap_or(TOP_LEVEL)
    }

    /// The Morton code of the cell holding the minimum corner at `level`.
    fn cell(&self, level: u32) -> u64 {
        let shift = CELL_SHIFT + level;
        let axes = self
            .min
            .map(|coordinate| ((coordinate + OFFSET) as u64) >> shift);
        (0..21).fold(0, |code, bit| {
            code | (0..3).fold(0, |bits, axis| {
                bits | ((axes[axis] >> bit) & 1) << (3 * bit + axis)
            })
        })
    }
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

    /// The grid level of the box: cells there are `2^(10 + level)` wide.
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
            level: level as u8,
            cell: aabb.cell(level),
            id,
        }
    }

    /// The index with `id` placed at `aabb`. A box is removed by the same
    /// identity and box.
    pub fn insert(&self, id: Id, aabb: Aabb) -> Result<Self, N::Error> {
        self.tree
            .insert(Self::key(id, &aabb), aabb)
            .map(Self::from_tree)
    }

    pub fn remove(&self, id: Id, aabb: &Aabb) -> Result<Self, N::Error> {
        self.tree.remove(&Self::key(id, aabb)).map(Self::from_tree)
    }

    /// The index with its unpersisted nodes persisted; see [`PTree::flush`].
    pub fn flush(&self) -> Result<Self, N::Error> {
        self.tree.flush().map(Self::from_tree)
    }

    /// Calls `each` for every box overlapping `query`, entering only
    /// subtrees whose bounds overlap it. Returns the nodes entered.
    pub fn query(&self, query: &Aabb, mut each: impl FnMut(&Id, &Aabb)) -> Result<usize, N::Error> {
        self.tree.visit(
            ..,
            |summary| {
                summary
                    .bounds
                    .is_some_and(|bounds| bounds.intersects(query))
            },
            |key, aabb| {
                if aabb.intersects(query) {
                    each(&key.id, aabb);
                }
            },
        )
    }
}
