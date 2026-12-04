use std::num::NonZeroUsize;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

/// Result cardinality and request scope for an already selected product. These controls
/// cannot select a second basis or change the operation's retained occurrence.
pub struct WorthQueryProductQueryControls<'request> {
    maximum_results: NonZeroUsize,
    request: &'request WorthQueryRequestScope,
}

impl<'request> WorthQueryProductQueryControls<'request> {
    pub fn new(maximum_results: NonZeroUsize, request: &'request WorthQueryRequestScope) -> Self {
        Self {
            maximum_results,
            request,
        }
    }
}

impl<'request> WorthQueryProductQueryControls<'request> {
    pub const fn maximum_results(&self) -> NonZeroUsize {
        self.maximum_results
    }

    pub const fn request(&self) -> &'request WorthQueryRequestScope {
        self.request
    }
}
