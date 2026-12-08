//! A hierarchical-grid spatial index: each box is keyed by the coarsest-fit
//! grid level and the Morton code of its cell there, so a giant face sits on
//! its own level and never widens the bounds of the small boxes beside it.

use crate::error::Error;
use crate::node::{HeapNodeStore, NodeStore};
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
pub struct SpatialIndex<Id, N = HeapNodeStore> {
    tree: PTree<GridKey<Id>, Aabb, BoxSummary, N>,
}

impl<Id, N> SpatialIndex<Id, N>
where
    Id: Ord + Clone,
    N: NodeStore<GridKey<Id>, Aabb, BoxSummary>,
{
    pub fn new(store: N) -> Self {
        Self {
            tree: PTree::new(store),
        }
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

    /// Places `id` at `aabb`. A box is removed by the same identity and box.
    pub fn insert(&mut self, id: Id, aabb: Aabb) {
        self.tree.insert(Self::key(id, &aabb), aabb);
    }

    pub fn remove(&mut self, id: Id, aabb: &Aabb) {
        self.tree.remove(&Self::key(id, aabb));
    }

    /// Calls `each` for every box overlapping `query`, entering only
    /// subtrees whose bounds overlap it. Returns the nodes entered.
    pub fn query(&self, query: &Aabb, mut each: impl FnMut(&Id, &Aabb)) -> usize {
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

    /// The tree underneath, for its summary and height.
    pub fn tree(&self) -> &PTree<GridKey<Id>, Aabb, BoxSummary, N> {
        &self.tree
    }
}
