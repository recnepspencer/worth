//! The kernel-state cell pool lends cells, never state; together these courts
//! replay `cell_vector` of `specs/lean/warm_scope_and_binding_reuse`.
use std::rc::Rc;

use super::super::{KernelContext, KernelStop, RunLimits};
use super::CELLS;

fn pooled() -> usize {
    CELLS.with(|cells| cells.borrow().len())
}

/// A finished scope that charged work and latched its ceiling stop.
fn finished_scope_with_a_latched_stop() -> KernelContext<'static, 'static> {
    let mut context =
        KernelContext::new(RunLimits::for_run(None, false).within_work_ceiling(Some(3)));
    assert_eq!(context.checkpoint(2), Ok(()));
    assert_eq!(context.checkpoint(2), Err(KernelStop::WorkCeiling));
    assert_eq!(context.checkpoint_stop(), Some(KernelStop::WorkCeiling));
    context
}

#[test]
fn a_reused_cell_carries_nothing_from_the_scope_that_finished_in_it() {
    let finished = finished_scope_with_a_latched_stop();
    let before = pooled();
    drop(finished);
    assert_eq!(
        pooled(),
        before + 1,
        "the exclusive cell returns to the pool"
    );

    let mut next = KernelContext::new(RunLimits::for_run(None, false));
    assert_eq!(pooled(), before, "the next scope takes the pooled cell");
    assert_eq!(next.cost(), (0, 0));
    assert_eq!(next.checkpoint_stop(), None);
    assert!(!next.nested_stopped());
    assert_eq!(next.remaining_work(), None, "no inherited ceiling");
    assert_eq!(next.checkpoint(5), Ok(()));
    assert_eq!(next.cost().0, 5);
}

#[test]
fn a_cell_another_owner_still_reaches_is_not_pooled() {
    let finished = finished_scope_with_a_latched_stop();
    let observer = Rc::clone(&finished.meter);
    let before = pooled();
    drop(finished);
    assert_eq!(pooled(), before);
    assert_eq!(
        observer.borrow().checkpoint_stop,
        Some(KernelStop::WorkCeiling),
        "the remaining owner still sees the scope's own state"
    );
}
