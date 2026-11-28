use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use worth_signal::facade::{AdmittedResourceRequest, InFlightResourceRequest};

use super::counters::BridgeAsyncRequestIdentityCounters;
use super::identity::{
    AdmittedBridgeAsyncRequestIdentity, BridgeAsyncInFlightRequestIdentity,
    BridgeAsyncRequestAdmissionRequest, BridgeAsyncRequestIdentity,
};

pub(crate) fn assemble_admitted_request_identity(
    runtime_key: u64,
    request: BridgeAsyncRequestAdmissionRequest,
    admitted_request: AdmittedResourceRequest,
    in_flight: InFlightResourceRequest,
) -> AdmittedBridgeAsyncRequestIdentity {
    let counters = BridgeAsyncRequestIdentityCounters::request_response_admitted();
    let descriptor = request.lowered().descriptor();
    let canonical_basis = Arc::<str>::from(format!(
        "bridge-async-request-identity|declaration={}|lowering={}|basis-binding={}|truth-view-basis={}|signal-node={}|signal-request-handle={}#{}|attempt={}|branch-epoch={}#{}|payload-contract={}|request-intent={}",
        request.lowered().declaration_identity().as_str(),
        request.lowered().lowering_identity().as_str(),
        request.basis_binding().binding_identity().as_str(),
        request.basis_binding().truth_view_basis().digest(),
        request.lowered().live_node().node(),
        admitted_request.handle().request_id().get(),
        admitted_request.handle().generation().get(),
        admitted_request.attempt().get(),
        admitted_request.handle().branch_epoch().branch_id().0,
        admitted_request.handle().branch_epoch().restore_epoch(),
        descriptor.payload_contract_digest().as_str(),
        in_flight.request_intent_digest().as_str(),
    ));
    let digest = canonical_digest(&canonical_basis);
    let request_identity = BridgeAsyncRequestIdentity::admit_bridge_owned(
        digest.for_domain("bridge-async-request-identity-id"),
    );
    let in_flight_identity =
        BridgeAsyncInFlightRequestIdentity::new(&request_identity, in_flight.clone(), counters);

    AdmittedBridgeAsyncRequestIdentity::new(
        runtime_key,
        request_identity,
        request.lowered().clone(),
        request.basis_binding().clone(),
        admitted_request,
        Arc::from(in_flight.request_intent_digest().as_str().to_owned()),
        in_flight_identity,
        counters,
        canonical_basis,
        Arc::from(digest.for_domain("bridge-async-request-identity")),
    )
}
