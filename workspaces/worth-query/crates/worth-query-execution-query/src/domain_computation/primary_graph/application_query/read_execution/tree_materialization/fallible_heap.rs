//! One in-place heap ordering; callers own comparisons, swaps and their controls.
use std::cmp::Ordering;
pub trait Heap {
    type Error;
    fn len(&self) -> usize;
    fn compare(&mut self, left: usize, right: usize) -> Result<Ordering, Self::Error>;
    fn swap(&mut self, left: usize, right: usize) -> Result<(), Self::Error>;
}
pub fn sort<H: Heap>(heap: &mut H) -> Result<(), H::Error> {
    let len = heap.len();
    for root in (0..len / 2).rev() {
        sift(heap, root, len)?;
    }
    for end in (1..len).rev() {
        heap.swap(0, end)?;
        sift(heap, 0, end)?;
    }
    Ok(())
}
fn sift<H: Heap>(heap: &mut H, mut root: usize, end: usize) -> Result<(), H::Error> {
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
