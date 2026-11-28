//! Keeps the admitted request cancellation registration alive during validation.
use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Wake, Waker},
};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_relational::facade::mvcc::{RelationalCancellationSource, RelationalOperationControl};

pub(in crate::domain_computation::primary_graph) struct ValidationRequestControl {
    relational: RelationalOperationControl,
    _registration: Pin<Box<dyn Future<Output = ()> + Send>>,
}

struct CancelValidation(RelationalCancellationSource);
impl Wake for CancelValidation {
    fn wake(self: Arc<Self>) {
        self.0.cancel();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.cancel();
    }
}

impl ValidationRequestControl {
    /// `admitted_at` is the operation's single trusted admission instant;
    /// Relational lends it unchanged to every installed invariant.
    pub fn new(
        request: &WorthQueryRequestScope,
        admitted_at: Option<worth_foundational::facade::CanonicalTimestamp>,
    ) -> Self {
        let cancellation = Arc::new(CancelValidation(RelationalCancellationSource::new()));
        let waker = Waker::from(Arc::clone(&cancellation));
        let token = request.cancellation().clone();
        let mut registration: Pin<Box<dyn Future<Output = ()> + Send>> =
            Box::pin(async move { token.cancelled().await });
        if registration
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_ready()
        {
            cancellation.0.cancel();
        }
        let relational = RelationalOperationControl::from(cancellation.0.token());
        let relational = match request.deadline() {
            Some(deadline) => relational.with_deadline(deadline),
            None => relational,
        };
        let relational = match admitted_at {
            Some(admitted_at) => relational.with_admission_time(admitted_at),
            None => relational,
        };
        Self {
            relational,
            _registration: registration,
        }
    }
    pub(in crate::domain_computation::primary_graph) fn relational(&self) -> &RelationalOperationControl {
        &self.relational
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use worth_query_admission::facade::authenticated_principal::WorthQueryCancellationSource;
    use worth_relational::facade::mvcc::RelationalOperationInterruption;

    #[test]
    fn live_request_control_preserves_cancellation_and_exact_deadline() {
        let source = WorthQueryCancellationSource::new();
        let request = WorthQueryRequestScope::new(
            Some(worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system().now() + Duration::from_secs(30)),
            source.token(), worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system());
        let control = ValidationRequestControl::new(&request, None);
        assert_eq!(control.relational().interruption(), None);
        source.cancel();
        assert_eq!(
            control.relational().interruption(),
            Some(RelationalOperationInterruption::Cancelled)
        );
        let deadline = WorthQueryRequestScope::new(
            Some(worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system().now()),
            WorthQueryCancellationSource::new().token(), worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system());
        let timed = ValidationRequestControl::new(&deadline, None);
        assert_eq!(
            timed.relational().interruption(),
            Some(RelationalOperationInterruption::TimedOut)
        );
    }
}
