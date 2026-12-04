//! A host call cannot acquire a second budget while its advancement is active.
use std::{cell::Cell, marker::PhantomData, rc::Rc};
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
thread_local! { static ACTIVE: Cell<bool> = const { Cell::new(false) }; }
/// Thread-bound plumbing for admission, never a way to obtain execution authority.
pub struct OpeningCustody {
    _thread: PhantomData<Rc<()>>,
}
impl OpeningCustody {
    pub(super) fn enter() -> Result<Self, WorthQueryAdvancementDenial> {
        ACTIVE.with(|active| {
            if worth_execution::ExecutionOwnerContext::is_active() || active.replace(true) {
                let denial = WorthQueryAdvancementDenial::NestedOpening;
                Err(denial)
            } else {
                Ok(Self {
                    _thread: PhantomData,
                })
            }
        })
    }
}
impl Drop for OpeningCustody {
    fn drop(&mut self) {
        ACTIVE.with(|active| active.set(false));
    }
}

mod court_doors_for_test;
