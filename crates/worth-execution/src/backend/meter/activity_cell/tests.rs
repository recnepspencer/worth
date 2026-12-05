//! A vacated activity cell is reused only once its last holder drops, and
//! always reset whole; these courts replay `specs/lean/execution_scope_allocs`.
use std::sync::atomic::Ordering;

use super::{ActivityCell, PhysicalActivity, Reusable, WorkerActivity, VACATED_CELLS};

fn vacated<T: Reusable>() -> usize {
    T::vacated().with(|cells| cells.borrow().len())
}

fn counted_physical() -> ActivityCell<PhysicalActivity> {
    let cell = ActivityCell::<PhysicalActivity>::fresh();
    cell.current_memory.store(5, Ordering::Release);
    cell.peak_memory.store(9, Ordering::Release);
    cell.discarded_work.store(3, Ordering::Release);
    cell
}

#[test]
fn only_the_last_holder_vacates_and_the_next_run_takes_the_cell_reset() {
    let cell = counted_physical();
    let holder = cell.clone();
    let before = vacated::<PhysicalActivity>();
    drop(cell);
    assert_eq!(vacated::<PhysicalActivity>(), before, "a held cell stays");
    assert_eq!(holder.peak_memory.load(Ordering::Acquire), 9);
    drop(holder);
    assert_eq!(vacated::<PhysicalActivity>(), before + 1);
    let next = ActivityCell::<PhysicalActivity>::fresh();
    assert_eq!(
        vacated::<PhysicalActivity>(),
        before,
        "the next run reuses it"
    );
    assert_eq!(next.current_memory.load(Ordering::Acquire), 0);
    assert_eq!(next.peak_memory.load(Ordering::Acquire), 0);
    assert_eq!(next.discarded_work.load(Ordering::Acquire), 0);
}

#[test]
fn a_cell_a_plain_share_outlives_is_freed_not_vacated() {
    let cell = counted_physical();
    let share = cell.share();
    let before = vacated::<PhysicalActivity>();
    drop(cell);
    assert_eq!(share.peak_memory.load(Ordering::Acquire), 9);
    drop(share);
    assert_eq!(vacated::<PhysicalActivity>(), before);
}

#[test]
fn worker_cells_reset_their_current_and_peak_workers() {
    let cell = ActivityCell::<WorkerActivity>::fresh();
    cell.current.store(2, Ordering::Release);
    cell.peak.store(4, Ordering::Release);
    let before = vacated::<WorkerActivity>();
    drop(cell);
    assert_eq!(vacated::<WorkerActivity>(), before + 1);
    let next = ActivityCell::<WorkerActivity>::fresh();
    assert_eq!(next.current.load(Ordering::Acquire), 0);
    assert_eq!(next.peak.load(Ordering::Acquire), 0);
}

#[test]
fn a_thread_vacates_at_most_its_bound_of_cells() {
    let cells: Vec<_> = (0..=VACATED_CELLS)
        .map(|_| ActivityCell::<WorkerActivity>::fresh())
        .collect();
    drop(cells);
    assert_eq!(vacated::<WorkerActivity>(), VACATED_CELLS);
}
