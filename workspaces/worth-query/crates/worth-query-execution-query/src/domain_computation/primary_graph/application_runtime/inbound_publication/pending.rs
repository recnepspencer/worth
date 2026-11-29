//! Exclusive handoff between a completion publication and retained custody.
use crate::domain_computation::application_aftermath::ExternalEffectCorrelationIdentity;
use crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphProvider;

/// Keeps terminal reconstruction fenced until the caller installs the exact
/// World outcome in its retained custody. Refusal and unwind release the fence.
pub(in crate::domain_computation::primary_graph::application_runtime) struct PendingCompletion<'a> {
    provider: &'a WorthQueryPrimaryGraphProvider,
    correlation: ExternalEffectCorrelationIdentity,
    handed_off: bool,
}

impl<'a> PendingCompletion<'a> {
    pub(in super::super) fn claim(
        provider: &'a WorthQueryPrimaryGraphProvider,
        correlation: ExternalEffectCorrelationIdentity,
    ) -> Option<Self> {
        provider
            .claim_inbound_completion_publication(correlation)
            .then(|| Self {
                provider,
                correlation,
                handed_off: false,
            })
    }

    pub(in crate::domain_computation::primary_graph::application_runtime) fn handoff(mut self) {
        self.handed_off = true;
    }
}

impl Drop for PendingCompletion<'_> {
    fn drop(&mut self) {
        if !self.handed_off {
            self.provider
                .clear_inbound_completion_publication_pending(&self.correlation);
        }
    }
}

/// Restores a claimed custody slot if the publication path exits before
/// writing the matching outcome. The closure must check the original slot.
pub(in crate::domain_computation::primary_graph::application_runtime) struct RetryCompletion<
    F: FnMut(),
>(pub F);

impl<F: FnMut()> Drop for RetryCompletion<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}
