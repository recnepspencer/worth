//! The one carried tail page of a serving residency. Each WAL-first commit's
//! staged tail page replaces it and the next inline tail load takes it, so it
//! retains at most one page-sized buffer. A carry that is taken by another
//! load, replaced, or refused costs only the ordinary admission it would have
//! skipped; correctness never depends on its presence.

use std::sync::{Mutex, PoisonError};

use crate::physical_runtime::integrity::CarriedInlinePageAdmission;

#[derive(Default)]
pub(super) struct CarriedInlinePageSlot(Mutex<Option<CarriedInlinePageAdmission>>);

impl CarriedInlinePageSlot {
    pub(super) fn replace(&self, carried: CarriedInlinePageAdmission) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(carried);
    }

    pub(super) fn take(&self) -> Option<CarriedInlinePageAdmission> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}
