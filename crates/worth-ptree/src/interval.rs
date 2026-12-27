//! Inverse predicates: stored intervals, found by the points they contain.

use crate::edit::Edit;
use crate::error::Error;
use crate::store::{HeapNodeStore, NodeStore};
use crate::summary::Summary;
use crate::tree::PTree;

/// A closed interval `lower..=upper` with `lower <= upper`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Interval<B> {
    lower: B,
    upper: B,
}

impl<B: Ord> Interval<B> {
    pub fn new(lower: B, upper: B) -> Result<Self, Error> {
        if lower > upper {
            return Err(Error::InvertedInterval);
        }
        Ok(Self { lower, upper })
    }

    pub fn lower(&self) -> &B {
        &self.lower
    }

    pub fn upper(&self) -> &B {
        &self.upper
    }
}

/// The interval count, least lower bound and greatest upper bound below a
/// node, so a stabbing query skips every subtree that cannot contain a point.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntervalSummary<B> {
    count: u64,
    lowest: Option<B>,
    highest: Option<B>,
}

impl<B: Clone> IntervalSummary<B> {
    /// A summary decoded from a page: `count` intervals between `lowest`
    /// and `highest`.
    pub fn new(count: u64, lowest: Option<B>, highest: Option<B>) -> Self {
        Self {
            count,
            lowest,
            highest,
        }
    }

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

    fn leaf(entries: &[((B, Id), B)]) -> Self {
        let lowest = entries.first().map(|((low, _), _)| low.clone());
        let highest = entries.iter().map(|(_, high)| high).max().cloned();
        Self::new(worth_id::usize_to_u64(entries.len()), lowest, highest)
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

/// A validated interval replacement or a removal identified by its lower bound.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IntervalEdit<B, Id> {
    Put(Id, Interval<B>),
    Remove(Id, B),
}

/// Closed intervals by identity, for the predicates a changed value
/// satisfies. Each is keyed by its lower bound and identity.
#[derive(Clone, Debug)]
pub struct IntervalIndex<B, Id, N = HeapNodeStore>
where
    N: NodeStore<(B, Id), B, IntervalSummary<B>>,
{
    tree: PTree<(B, Id), B, IntervalSummary<B>, N>,
}

impl<B, Id, N> IntervalIndex<B, Id, N>
where
    B: Ord + Clone,
    Id: Ord + Clone,
    N: NodeStore<(B, Id), B, IntervalSummary<B>> + Clone,
{
    pub fn new(store: N) -> Self {
        Self::from_tree(PTree::new(store))
    }

    /// The index whose intervals `tree` holds, such as one reopened with
    /// [`PTree::from_cold_root`].
    pub fn from_tree(tree: PTree<(B, Id), B, IntervalSummary<B>, N>) -> Self {
        Self { tree }
    }

    /// The tree underneath, for its summary and root handle.
    pub fn tree(&self) -> &PTree<(B, Id), B, IntervalSummary<B>, N> {
        &self.tree
    }

    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }

    pub fn insert(&self, id: Id, interval: Interval<B>) -> Result<Self, N::Error> {
        self.edit_batch([IntervalEdit::Put(id, interval)])
    }

    /// The index without the interval `id` registered with `lower`.
    pub fn remove(&self, id: Id, lower: B) -> Result<Self, N::Error> {
        self.edit_batch([IntervalEdit::Remove(id, lower)])
    }

    /// Apply in order. To move an interval, remove its old lower bound
    /// before the put. The last edit per (lower bound, identity) wins.
    pub fn edit_batch(
        &self,
        edits: impl IntoIterator<Item = IntervalEdit<B, Id>>,
    ) -> Result<Self, N::Error> {
        let edits = edits.into_iter().map(|edit| match edit {
            IntervalEdit::Put(id, Interval { lower, upper }) => Edit::Put((lower, id), upper),
            IntervalEdit::Remove(id, lower) => Edit::Remove((lower, id)),
        });
        self.tree.edit_batch(edits).map(Self::from_tree)
    }

    /// The index with its unpersisted nodes persisted; see [`PTree::flush`].
    pub fn flush(&self) -> Result<Self, N::Error> {
        self.tree.flush().map(Self::from_tree)
    }

    /// Calls `each` for every interval containing `point`. Returns the nodes
    /// entered.
    pub fn stab(&self, point: &B, mut each: impl FnMut(&Id, &B, &B)) -> Result<usize, N::Error> {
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
