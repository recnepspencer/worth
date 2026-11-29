//! Shared read ordering with fallible admission at comparisons and swaps.
use std::cmp::Ordering;
pub trait ReadOrder {
    type Error;
    fn positions(&self) -> usize;
    fn compare(&mut self, left: usize, right: usize) -> Result<Ordering, Self::Error>;
    fn swap(&mut self, left: usize, right: usize) -> Result<(), Self::Error>;
}
pub fn sort<H: ReadOrder>(heap: &mut H) -> Result<(), H::Error> {
    order(heap, false)
}

pub(super) fn order<H: ReadOrder>(heap: &mut H, heapified: bool) -> Result<(), H::Error> {
    let len = heap.positions();
    if !heapified {
        for root in (0..len / 2).rev() {
            sift(heap, root, len)?;
        }
    }
    for end in (1..len).rev() {
        heap.swap(0, end)?;
        sift(heap, 0, end)?;
    }
    Ok(())
}
pub(super) fn sift<H: ReadOrder>(
    heap: &mut H,
    mut root: usize,
    end: usize,
) -> Result<(), H::Error> {
    loop {
        let left = root.saturating_mul(2).saturating_add(1);
        if left >= end {
            return Ok(());
        }
        let right = left + 1;
        let greater = if right < end && heap.compare(left, right)? == Ordering::Less {
            right
        } else {
            left
        };
        if heap.compare(root, greater)? != Ordering::Less {
            return Ok(());
        }
        heap.swap(root, greater)?;
        root = greater;
    }
}
