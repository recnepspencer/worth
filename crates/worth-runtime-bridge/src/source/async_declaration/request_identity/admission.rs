use worth_signal::facade::{
    AdmittedResourceRequest, InFlightResourceRequest, ResourceRequestIntent,
};

use super::super::LoweredBridgeAsyncSourceDeclaration;
use super::binding::ValidatedBridgeAsyncRequestBasisBinding;
use super::identity::{AdmittedBridgeAsyncRequestIdentity, BridgeAsyncRequestAdmissionRequest};
use super::identity_assembly::assemble_admitted_request_identity;
use super::rejection::{
    BridgeAsyncRequestIdentityRejection, BridgeAsyncRequestIdentityRejectionKind,
};
use super::validation::validate_shared_binding;
use crate::signal_runtime::{BridgeSignalRuntime, BridgeSignalState};

impl BridgeAsyncRequestAdmissionRequest {
    pub fn request_response(
        lowered: &LoweredBridgeAsyncSourceDeclaration,
        basis_binding: &ValidatedBridgeAsyncRequestBasisBinding,
    ) -> Result<Self, BridgeAsyncRequestIdentityRejection> {
        validate_shared_binding(lowered, basis_binding)?;
        Ok(Self::new(lowered.clone(), basis_binding.clone()))
    }
}

impl AdmittedBridgeAsyncRequestIdentity {
    pub(crate) fn admit(
        runtime_key: u64,
        state: &mut BridgeSignalState,
        request: BridgeAsyncRequestAdmissionRequest,
    ) -> Result<Self, BridgeAsyncRequestIdentityRejection> {
        if !state.admits_local_resource(request.lowered()) {
            return Err(BridgeAsyncRequestIdentityRejection::new(
                BridgeAsyncRequestIdentityRejectionKind::SignalRequestAdmissionRejected,
                "Bridge async source is not installed by this Signal owner",
            ));
        }
        let node = request.lowered().live_node();
        let runtime = state.runtime();
        let report = runtime
            .admit_resource_request(ResourceRequestIntent::new(node))
            .map_err(signal_request_rejected)?;
        let in_flight = match admitted_in_flight(
            runtime,
            report.admitted_request(),
            request.lowered().declaration_identity().as_str(),
        ) {
            Ok(in_flight) => in_flight,
            Err(denial) => {
                cancel_admitted_request(runtime, report.admitted_request())?;
                return Err(denial);
            }
        };
        Ok(assemble_admitted_request_identity(
            runtime_key,
            request,
            report.admitted_request(),
            in_flight,
        ))
    }
}

fn cancel_admitted_request(
    runtime: &mut BridgeSignalRuntime,
    admitted: AdmittedResourceRequest,
) -> Result<(), BridgeAsyncRequestIdentityRejection> {
    runtime
        .cancel_resource_request(
            admitted.handle(),
            worth_signal::facade::ResourceCancellationReason::HostRequested,
        )
        .map(|_| ())
        .map_err(signal_request_rejected)
}

pub(crate) fn admit_from_owned_signal_request(
    runtime_key: u64,
    request: BridgeAsyncRequestAdmissionRequest,
    admitted_request: AdmittedResourceRequest,
    in_flight: InFlightResourceRequest,
) -> Result<AdmittedBridgeAsyncRequestIdentity, BridgeAsyncRequestIdentityRejection> {
    if admitted_request.handle() != in_flight.handle() {
        return Err(BridgeAsyncRequestIdentityRejection::new(
            BridgeAsyncRequestIdentityRejectionKind::InFlightRequestMissing,
            "Signal owned service returned mismatched request and in-flight identities",
        ));
    }
    Ok(assemble_admitted_request_identity(
        runtime_key,
        request,
        admitted_request,
        in_flight,
    ))
}

fn admitted_in_flight(
    runtime: &mut BridgeSignalRuntime,
    admitted_request: AdmittedResourceRequest,
    declaration_identity: &str,
) -> Result<InFlightResourceRequest, BridgeAsyncRequestIdentityRejection> {
    runtime
        .in_flight_resource_request(admitted_request.handle())
        .cloned()
        .ok_or_else(|| {
            BridgeAsyncRequestIdentityRejection::new(
                BridgeAsyncRequestIdentityRejectionKind::InFlightRequestMissing,
                format!(
                    "signal runtime admitted bridge async request identity `{declaration_identity}` but did not retain an in-flight request for handle {}#{}",
                    admitted_request.handle().request_id().get(),
                    admitted_request.handle().generation().get(),
                ),
            )
        })
}

fn signal_request_rejected(
    error: worth_signal::facade::SignalError,
) -> BridgeAsyncRequestIdentityRejection {
    BridgeAsyncRequestIdentityRejection::new(
        BridgeAsyncRequestIdentityRejectionKind::SignalRequestAdmissionRejected,
        error.to_string(),
    )
}
