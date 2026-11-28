use crate::facade::tests::subscription::support::temporal_async_closeout_request;
use crate::facade::BridgeSubscriptionTemporalAsyncCertificationCloseoutArtifact;

pub(crate) fn sealed_phase_18_closeout(
    resource_request: worth_execution::ExecutionRequest<'_, '_>,
) -> BridgeSubscriptionTemporalAsyncCertificationCloseoutArtifact {
    BridgeSubscriptionTemporalAsyncCertificationCloseoutArtifact::seal(
        temporal_async_closeout_request(resource_request),
    )
    .expect("phase 18 closeout should seal in harness support")
}
