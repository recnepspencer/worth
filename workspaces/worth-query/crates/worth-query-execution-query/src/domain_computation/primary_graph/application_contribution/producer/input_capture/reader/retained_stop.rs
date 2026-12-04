//! The first stop of a capture outlives every caller that ignores it.
use crate::domain_computation::primary_graph::{fragment_view::RefusalRetention, FragmentDenial};
use std::cell::RefCell;
use {
    super::InputCaptureStop,
    worth_query_execution_lineage::facade::handler_outcome::HandlerExecutionDenial,
};

#[derive(Default)]
pub struct RetainedStop(RefCell<Option<InputCaptureStop>>);

impl RetainedStop {
    /// Keeps `cause` unless an earlier stop is kept, and returns the kept one.
    pub fn keep(&self, cause: InputCaptureStop) -> InputCaptureStop {
        self.0.borrow_mut().get_or_insert(cause).clone()
    }

    pub fn first(&self) -> Option<InputCaptureStop> {
        self.0.borrow().clone()
    }
}

impl RefusalRetention for RetainedStop {
    fn retain(&self, refusal: FragmentDenial) -> FragmentDenial {
        let first = self.keep(InputCaptureStop::read(refusal));
        FragmentDenial::Read(HandlerExecutionDenial::new(first))
    }
}
