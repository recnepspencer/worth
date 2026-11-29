//! Stable owner-read ordering through funded position arrays.
use super::super::Cause;
use super::read_order::{self, ReadOrder};
use std::{cell::Cell, cmp::Ordering};
use worth_execution::{
    ExecutionAllocationDenialClass as Allocation, ExecutionArray,
    ExecutionPhysicalAllocationDenialKind as Physical, ExecutionRequest,
    ExecutionRequestArrayBuilder, ExecutionRequestArrayDenial as ArrayStop,
};

fn array_stop(cause: ArrayStop) -> Cause {
    match cause {
        ArrayStop::Request(cause) => cause.into(),
        ArrayStop::Allocation(cause) => match cause.classify() {
            Allocation::Request(cause) => cause.into(),
            Allocation::Physical(Physical::Layout) => Cause::MemoryOverflow,
            Allocation::Physical(Physical::Allocator) => Cause::AllocationFailed,
            Allocation::Physical(
                Physical::CapacityMismatch
                | Physical::WriteBeyondReserved
                | Physical::UninitializedElement
                | Physical::IncompleteSeal,
            ) => Cause::ResultCapacityExceeded,
        },
    }
}
fn span<E>(
    execution: &ExecutionRequest<'_, '_>,
    work: &impl Fn(usize) -> Result<(), E>,
    refuse: impl Fn(Cause) -> E,
    count: usize,
    ordinals: bool,
) -> Result<ExecutionArray<Cell<usize>>, E> {
    let mut result = ExecutionRequestArrayBuilder::allocate(*execution, count)
        .map_err(|cause| refuse(array_stop(cause)))?;
    for index in 0..count {
        work(1)?;
        result
            .push(Cell::new(if ordinals { index } else { 0 }))
            .map_err(|cause| refuse(array_stop(cause)))?;
    }
    result.seal().map_err(|cause| refuse(array_stop(cause)))
}
struct Ordinals<'a, T, F, Work> {
    positions: ExecutionArray<Cell<usize>>,
    values: &'a [T],
    work: Work,
    compare: F,
}
impl<T, E, F, Work> ReadOrder for Ordinals<'_, T, F, Work>
where
    F: FnMut(&T, &T) -> Result<Ordering, E>,
    Work: Fn(usize) -> Result<(), E>,
{
    type Error = E;
    fn positions(&self) -> usize {
        self.positions.len()
    }
    fn compare(&mut self, left: usize, right: usize) -> Result<Ordering, E> {
        let left = self.positions[left].get();
        let right = self.positions[right].get();
        Ok((self.compare)(&self.values[left], &self.values[right])?.then_with(|| left.cmp(&right)))
    }
    fn swap(&mut self, left: usize, right: usize) -> Result<(), E> {
        (self.work)(4)?;
        let value = self.positions[left].get();
        self.positions[left].set(self.positions[right].get());
        self.positions[right].set(value);
        Ok(())
    }
}
/// Stable source ordering without copying any retained field or endpoint.
pub fn stable<T, E>(
    execution: &ExecutionRequest<'_, '_>,
    values: &mut [T],
    work: impl Fn(usize) -> Result<(), E>,
    refuse: impl Fn(Cause) -> E + Copy,
    compare: impl FnMut(&T, &T) -> Result<Ordering, E>,
) -> Result<(), E> {
    if values.len() < 2 {
        return Ok(());
    }
    let mut heap = Ordinals {
        positions: span(execution, &work, refuse, values.len(), true)?,
        values,
        work: &work,
        compare,
    };
    read_order::sort(&mut heap)?;
    let inverse = span(execution, &work, refuse, values.len(), false)?;
    for rank in 0..heap.positions.len() {
        work(2)?;
        inverse[heap.positions[rank].get()].set(rank);
    }
    let Ordinals {
        positions, compare, ..
    } = heap;
    drop(compare);
    drop(positions); // End the immutable source borrow before permutation.
    for index in 0..values.len() {
        loop {
            work(1)?;
            let target = inverse[index].get();
            if target == index {
                break;
            }
            work(4)?;
            values.swap(index, target);
            let next = inverse[target].get();
            inverse[target].set(target);
            inverse[index].set(next);
        }
    }
    Ok(())
}
