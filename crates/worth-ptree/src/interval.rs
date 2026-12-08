//! Inverse predicates: stored intervals, found by the points they contain.

use crate::error::Error;
use crate::node::{HeapNodeStore, NodeStore};
use crate::summary::Summary;
use crate::tree::PTree;

/// The interval count, least lower bound and greatest upper bound below a
/// node, so a stabbing query skips every subtree that cannot contain a point.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntervalSummary<B> {
    count: u64,
    lowest: Option<B>,
    highest: Option<B>,
}

impl<B: Clone> IntervalSummary<B> {
    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn lowest(&self) -> Option<&B> {
        self.lowest.as_ref()
    }

    pub fn highest(&self) -> Option<&B> {
        self.highest.as_ref()
    }

    fn may_contain(&self, point: &B) -> bool
    where
        B: Ord,
    {
        self.lowest.as_ref().is_some_and(|low| low <= point)
            && self.highest.as_ref().is_some_and(|high| point <= high)
    }
}

impl<B: Ord + Clone, Id> Summary<(B, Id), B> for IntervalSummary<B> {
    fn empty() -> Self {
        Self {
            count: 0,
            lowest: None,
            highest: None,
        }
    }

    fn entry(key: &(B, Id), upper: &B) -> Self {
        Self {
            count: 1,
            lowest: Some(key.0.clone()),
            highest: Some(upper.clone()),
        }
    }

    fn combine(&self, right: &Self) -> Self {
        let pick = |left: &Option<B>, right: &Option<B>, keep_left: fn(&B, &B) -> bool| match (
            left, right,
        ) {
            (Some(l), Some(r)) => Some(if keep_left(l, r) {
                l.clone()
            } else {
                r.clone()
            }),
            (l, r) => l.clone().or_else(|| r.clone()),
        };
        Self {
            count: self.count.saturating_add(right.count),
            lowest: pick(&self.lowest, &right.lowest, |l, r| l <= r),
            highest: pick(&self.highest, &right.highest, |l, r| l >= r),
        }
    }
}

/// Closed intervals `lower..=upper` by identity, for the predicates a
/// changed value satisfies.
#[derive(Clone, Debug)]
pub struct IntervalIndex<B, Id, N = HeapNodeStore> {
    tree: PTree<(B, Id), B, IntervalSummary<B>, N>,
}

impl<B, Id, N> IntervalIndex<B, Id, N>
where
    B: Ord + Clone,
    Id: Ord + Clone,
    N: NodeStore<(B, Id), B, IntervalSummary<B>>,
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

    pub fn insert(&mut self, id: Id, lower: B, upper: B) -> Result<(), Error> {
        if lower > upper {
            return Err(Error::InvertedInterval);
        }
        self.tree.insert((lower, id), upper);
        Ok(())
    }

    /// Removes the interval `id` registered with `lower`.
    pub fn remove(&mut self, id: Id, lower: B) {
        self.tree.remove(&(lower, id));
    }

    /// Calls `each` for every interval containing `point`. Returns the nodes
    /// entered.
    pub fn stab(&self, point: &B, mut each: impl FnMut(&Id, &B, &B)) -> usize {
        self.tree.visit(
            ..,
            |summary| summary.may_contain(point),
            |(lower, id), upper| {
                if lower <= point && point <= upper {
                    each(id, lower, upper);
                }
            },
        )
    }
}
