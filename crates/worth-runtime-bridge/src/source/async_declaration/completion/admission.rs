use worth_signal::facade::ResourceCompletionAdmissionReport;

use super::super::AdmittedBridgeAsyncRequestIdentity;
use super::admitted::AdmittedBridgeAsyncCompletion;
use super::completion::BridgeAsyncCompletionAdmissionReport;
use super::counters::BridgeAsyncCompletionCounters;
use super::denied::BridgeAsyncDeniedCompletion;
use super::envelope::ValidatedBridgeAsyncCompletionEnvelope;

pub(crate) fn map_owned_signal_report(
    request_identity: AdmittedBridgeAsyncRequestIdentity,
    validated_envelope: ValidatedBridgeAsyncCompletionEnvelope,
    signal_report: ResourceCompletionAdmissionReport,
) -> BridgeAsyncCompletionAdmissionReport {
    match (
        signal_report.admitted_completion(),
        signal_report.denied_completion(),
    ) {
        (Some(admitted), None) => {
            BridgeAsyncCompletionAdmissionReport::admitted(AdmittedBridgeAsyncCompletion::new(
                request_identity,
                validated_envelope,
                admitted,
                BridgeAsyncCompletionCounters::admitted_request_response(),
            ))
        }
        (None, Some(denied)) => {
            BridgeAsyncCompletionAdmissionReport::denied(BridgeAsyncDeniedCompletion::new(
                request_identity,
                validated_envelope,
                denied,
                BridgeAsyncCompletionCounters::denied_request_response(),
            ))
        }
        _ => unreachable!("signal resource completion admission must return exactly one outcome"),
    }
}
