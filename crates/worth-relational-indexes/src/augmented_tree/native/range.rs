//! Ordered range folds consume only the split node and two boundary paths.
use super::*;
use std::ops::{Bound, RangeBounds};

impl<D: RelationalAugmentedIndexDomain<Slot>, Slot: Copy + Ord> RelationalAugmentedIndex<D, Slot> {
    /// Fold the keys in the supplied interval in ascending order. O(log N)
    /// node accesses and combine calls, using O(log N) stack and no heap.
    /// An empty or inverted range returns `None`.
    pub fn summary(
        &self,
        range: impl RangeBounds<Slot>,
        work: &ExecutionWorkLoan,
    ) -> Result<Option<D::Summary>, AugmentedIndexDenial> {
        let bounds = (range.start_bound(), range.end_bound());
        if bounds == (Bound::Unbounded, Bound::Unbounded) {
            return self.root_summary(work);
        }
        work.checkpoint(1).map_err(AugmentedIndexDenial::Work)?;
        let mut next = self.root;
        while let Some(id) = next {
            work.checkpoint(1).map_err(AugmentedIndexDenial::Work)?;
            let node = self.node(id)?;
            if self.is_outside(node.source, bounds.0, Side::Lower, work)? {
                next = node.right;
            } else if self.is_outside(node.source, bounds.1, Side::Upper, work)? {
                next = node.left;
            } else {
                let left = self.boundary(node.left, bounds.0, Side::Lower, work)?;
                let right = self.boundary(node.right, bounds.1, Side::Upper, work)?;
                return self.fold_range(node, left, right, work);
            }
        }
        Ok(None)
    }

    fn boundary(
        &self,
        id: Option<usize>,
        bound: Bound<&Slot>,
        side: Side,
        work: &ExecutionWorkLoan,
    ) -> Result<Option<D::Summary>, AugmentedIndexDenial> {
        let Some(id) = id else {
            return Ok(None);
        };
        work.checkpoint(1).map_err(AugmentedIndexDenial::Work)?;
        let node = self.node(id)?;
        if bound == Bound::Unbounded {
            return Ok(Some(node.summary));
        }
        let (left, right) = match side {
            Side::Lower if self.is_outside(node.source, bound, side, work)? => {
                return self.boundary(node.right, bound, side, work);
            }
            Side::Upper if self.is_outside(node.source, bound, side, work)? => {
                return self.boundary(node.left, bound, side, work);
            }
            Side::Lower => (
                self.boundary(node.left, bound, side, work)?,
                node.right
                    .map(|child| self.node(child).map(|n| n.summary))
                    .transpose()?,
            ),
            Side::Upper => (
                node.left
                    .map(|child| self.node(child).map(|n| n.summary))
                    .transpose()?,
                self.boundary(node.right, bound, side, work)?,
            ),
        };
        self.fold_range(node, left, right, work)
    }

    fn is_outside(
        &self,
        key: Slot,
        bound: Bound<&Slot>,
        side: Side,
        work: &ExecutionWorkLoan,
    ) -> Result<bool, AugmentedIndexDenial> {
        let boundary = match bound {
            Bound::Unbounded => return Ok(false),
            Bound::Included(boundary) | Bound::Excluded(boundary) => *boundary,
        };
        let ordering = self
            .domain
            .compare(key, boundary, work)
            .map_err(AugmentedIndexDenial::Work)?
            .then_with(|| key.cmp(&boundary));
        Ok(match ordering {
            Ordering::Less => matches!(side, Side::Lower),
            Ordering::Equal => matches!(bound, Bound::Excluded(_)),
            Ordering::Greater => matches!(side, Side::Upper),
        })
    }

    fn fold_range(
        &self,
        node: Node<D, Slot>,
        left: Option<D::Summary>,
        right: Option<D::Summary>,
        work: &ExecutionWorkLoan,
    ) -> Result<Option<D::Summary>, AugmentedIndexDenial> {
        fold_copy_summaries(
            [left.as_ref(), Some(&node.own_summary), right.as_ref()],
            |units| work.checkpoint(units).map_err(AugmentedIndexDenial::Work),
            |left, right| Ok(self.domain.combine(left, right)),
        )
    }
}

#[derive(Clone, Copy)]
enum Side {
    Lower,
    Upper,
}
