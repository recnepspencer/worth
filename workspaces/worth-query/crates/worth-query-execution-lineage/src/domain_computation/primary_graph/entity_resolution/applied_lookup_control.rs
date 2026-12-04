//! Receiver-armed time progress at one named field's real applied entity lookup.
use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
struct Pending {
    runtime: crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity,
    field: &'static str,
    action: interruption_control::Action,
    triggered: Rc<Cell<bool>>,
}
thread_local! { static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) }; }
pub struct AppliedLookupTimeControlForTest {
    triggered: Rc<Cell<bool>>,
}
impl Drop for AppliedLookupTimeControlForTest {
    fn drop(&mut self) {
        PENDING.with(|pending| {
            let mut pending = pending.borrow_mut();
            if pending
                .as_ref()
                .is_some_and(|p| Rc::ptr_eq(&p.triggered, &self.triggered))
            {
                *pending = None;
            }
        });
    }
}
/// Applied lookups of other fields pass without spending the armed control.
pub fn trigger(installed: &WorthQueryInstalledEntityResolutionContext, field: &str) {
    let pending = PENDING.with(|pending| {
        let mut pending = pending.borrow_mut();
        if pending
            .as_ref()
            .is_some_and(|p| p.runtime == installed.runtime_authority && p.field == field)
        {
            pending.take()
        } else {
            None
        }
    });
    if let Some(pending) = pending {
        pending.triggered.set(true);
        pending.action.apply();
    }
}
