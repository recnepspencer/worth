//! The heap cell each admitted scope's kernel state lives in, reused on its
//! own thread instead of allocated per scope. Every scope still constructs its
//! state whole; the pool lends only the cell. A cell returns when its last
//! owner drops, and it is vacated first, so nothing a finished scope held
//! (limits, loans, captures, stops) outlives that scope or reaches a later one.
use std::{cell::RefCell, rc::Rc, sync::Arc};

use super::{
    cancellation_lineage::CancellationLineage, KernelContext, KernelState, NestedStop,
    NestedStopOwner, PhysicalActivity, RunLimits, WorkerActivity,
};

/// Deeper nesting than this allocates its extra cells per scope.
const POOLED_CELLS: usize = 32;

type KernelCell = Rc<RefCell<KernelState>>;

thread_local! {
    static CELLS: RefCell<Vec<KernelCell>> = const { RefCell::new(Vec::new()) };
    /// Shared by every vacant cell on this thread; no scope observes them.
    static VACANT_ACTIVITY: (Arc<WorkerActivity>, Arc<PhysicalActivity>) = Default::default();
}

/// A cell holding exactly `state`.
pub(super) fn acquire(state: KernelState) -> KernelCell {
    match CELLS
        .try_with(|cells| cells.borrow_mut().pop())
        .ok()
        .flatten()
    {
        Some(cell) => {
            let vacant = cell.replace(state);
            drop(vacant);
            cell
        }
        None => Rc::new(RefCell::new(state)),
    }
}

impl Drop for KernelContext<'_, '_> {
    fn drop(&mut self) {
        release(&self.meter);
    }
}

/// Vacates and pools a cell no other owner can reach.
fn release(cell: &KernelCell) {
    if Rc::strong_count(cell) != 1 || Rc::weak_count(cell) != 0 {
        return;
    }
    let Some(vacant) = vacant_state() else {
        return;
    };
    let Ok(mut state) = cell.try_borrow_mut() else {
        return;
    };
    let finished = std::mem::replace(&mut *state, vacant);
    drop(state);
    drop(finished);
    let _ = CELLS.try_with(|cells| {
        let mut cells = cells.borrow_mut();
        if cells.len() < POOLED_CELLS {
            cells.push(Rc::clone(cell));
        }
    });
}

fn vacant_state() -> Option<KernelState> {
    let (worker_activity, physical_activity) = VACANT_ACTIVITY
        .try_with(|(worker, physical)| (Arc::clone(worker), Arc::clone(physical)))
        .ok()?;
    Some(KernelState {
        issued_work_loan: None,
        limits: RunLimits {
            work_loan_affinity: None,
            cancellation: CancellationLineage::default(),
            deadline: None,
            ceiling: None,
            ceiling_owner: NestedStopOwner::Request,
            worker_activity: worker_activity.into(),
            physical_activity: physical_activity.into(),
            physical_cell_charged: false,
            force_serial: false,
            bound_to_lease: false,
            serial_memory: None,
            accounted: false,
        },
        accounting: None,
        nested_stop: NestedStop::Clear,
        pending_request_refusal: false,
        checkpoint_stop: None,
    })
}

#[cfg(test)]
mod tests;
