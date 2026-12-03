use std::sync::Arc;

use worth_signal::facade::{
    ResourceNodeDeclaration, ResourceObservationPolicyDeclaration, ResourcePayloadContract,
    ResourcePayloadContractId, ResourceTimeoutPolicyDeclaration, TemporalDuration,
};

use crate::facade::RuntimeBridge;
use crate::source::{
    BridgeAsyncSourceDeclarationRejection, LoweredBridgeAsyncSourceDeclaration,
    OriginalLoweringStorage,
};

pub(super) fn execution_declaration(
    runtime: &RuntimeBridge,
    instance_identity: &str,
    posture: Option<&super::BridgeManagedExecutionStepContract>,
    storage: OriginalLoweringStorage,
) -> Result<LoweredBridgeAsyncSourceDeclaration, BridgeAsyncSourceDeclarationRejection> {
    let deadline = posture.and_then(|contract| contract.deadline_nanos());
    let identity = match posture {
        None => atomic_declaration_identity(runtime, instance_identity),
        Some(_) => execution_source_identity(instance_identity, posture),
    };
    runtime.lower_local_async_resource(
        identity,
        |node| signal_declaration(node, deadline),
        Some(storage),
    )
}

/// Atomic requests share the lane's atomic execution node while it carries
/// no live request. A concurrent atomic request on the same runtime keeps its
/// own per-attempt node, exactly as every atomic request once did.
fn atomic_declaration_identity(runtime: &RuntimeBridge, instance_identity: &str) -> Arc<str> {
    let shared_is_idle = runtime
        .signal_runtime_custody
        .with_local_state(|state| {
            state.declared_resource_is_idle(crate::signal_runtime::ATOMIC_EXECUTION_IDENTITY)
        })
        .unwrap_or(false);
    if shared_is_idle {
        crate::signal_runtime::atomic_execution_identity()
    } else {
        execution_source_identity(instance_identity, None)
    }
}

pub(super) fn reissue_execution_declaration(
    runtime: &RuntimeBridge,
    instance_identity: &str,
    contract: &super::BridgeManagedExecutionStepContract,
    original: &LoweredBridgeAsyncSourceDeclaration,
) -> Result<LoweredBridgeAsyncSourceDeclaration, BridgeAsyncSourceDeclarationRejection> {
    let identity = execution_source_identity(instance_identity, Some(contract));
    let deadline = contract.deadline_nanos();
    let node = runtime
        .signal_runtime_custody
        .with_local_state(|state| {
            state.install_local_resource(&identity, |node| signal_declaration(node, deadline))
        })
        .map_err(|cause| {
            BridgeAsyncSourceDeclarationRejection::new(
                crate::source::BridgeAsyncSourceDeclarationRejectionKind::SignalDeclarationRejected,
                cause.to_string(),
            )
        })?
        .map_err(BridgeAsyncSourceDeclarationRejection::from_signal)?;
    Ok(original.reissued(identity, node))
}

fn execution_source_identity(
    instance_identity: &str,
    posture: Option<&super::BridgeManagedExecutionStepContract>,
) -> Arc<str> {
    let deadline = posture.and_then(|contract| contract.deadline_nanos());
    let posture_name = if posture.is_some() {
        "managed"
    } else {
        "atomic"
    };
    Arc::from(format!(
        "bridge-domain-execution:{posture_name}:{deadline:?}:{instance_identity}",
    ))
}

fn signal_declaration(
    node: worth_signal::facade::ResourceNodeId,
    deadline: Option<u64>,
) -> ResourceNodeDeclaration {
    let declaration = ResourceNodeDeclaration::new(
        node,
        ResourcePayloadContract::new(ResourcePayloadContractId::new(915_601))
            .with_max_payload_bytes(0),
    )
    .with_observation_policy(ResourceObservationPolicyDeclaration::LifecycleOnly);
    match deadline {
        Some(nanos) => declaration.with_timeout_policy(
            ResourceTimeoutPolicyDeclaration::TotalRequestLifetimeTimeout {
                timeout: TemporalDuration::temporal_duration(nanos_to_millis(nanos))
                    .expect("positive managed deadline converts to positive milliseconds"),
            },
        ),
        None => declaration,
    }
}

const fn nanos_to_millis(nanos: u64) -> u64 {
    nanos.saturating_add(999_999) / 1_000_000
}
