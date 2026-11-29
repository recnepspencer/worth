//! Admit reconstructed source records to Bridge's retained publication scope.
use super::super::installation::{
    WorthQueryConditionalRuntimeInstallationDenial as Denial,
    WorthQueryConditionalRuntimeInstallationDenialKind as Kind,
};
use super::super::temporal_reconstruction::WorthQueryReconstructedTemporalIntent;
use std::collections::BTreeMap;
use worth_query_execution_query::facade::ports::ConditionalRuntimeInstallationDenialInternalPort as _;
use worth_relational::facade::{
    identity::{EntityId, PartitionId},
    transactions::RecordRef,
};
use worth_runtime_bridge::facade::{
    BridgeInstalledConditionalLowering, BridgeRetainedTouchScope, BridgeRetainedTouchScopeDenial,
    BridgeSemanticLocality, RelationalBridgeRecordIdentityParts,
};

pub(super) fn successor<Clock, Input>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    predecessor: Option<&BridgeRetainedTouchScope>,
    intents: &BTreeMap<String, WorthQueryReconstructedTemporalIntent<Clock, Input>>,
    lowering: &BridgeInstalledConditionalLowering,
    maximum_records: Option<usize>,
) -> Result<BridgeRetainedTouchScope, Denial> {
    let unscoped_dependencies = lowering.semantic_dependencies().any(|dependency| {
        match dependency.locality() {
            BridgeSemanticLocality::WholeLogicalGraph => true,
            BridgeSemanticLocality::SourcePartition(_) => {
                dependency.source_record_identity().is_none()
                    && dependency.observation_record_identity().is_none()
            }
            BridgeSemanticLocality::SourceRecord | BridgeSemanticLocality::ManagedSourceRecord => false,
        }
    });
    // Each semantic dependency names at most one source and one observation record.
    let fixed_record_bound = lowering.semantic_dependencies().len().saturating_mul(2);
    BridgeRetainedTouchScope::extend(
        execution,
        predecessor,
        intents
            .values()
            .map(|intent| source_entity(intent.source_record()))
            .chain(lowering.fixed_input_records().take(fixed_record_bound).map(source_entity)),
        unscoped_dependencies,
        maximum_records,
    )
    .map_err(|cause| match cause {
        BridgeRetainedTouchScopeDenial::Capacity => Denial::from_kind_and_subject(
            Kind::RetentionCapacityExhausted,
            "conditional publication scope capacity exhausted",
        ),
        BridgeRetainedTouchScopeDenial::Allocation(cause) => Denial::from_kind_and_subject(
            Kind::RetentionAllocation(cause),
            "conditional publication scope allocation",
        ),
        BridgeRetainedTouchScopeDenial::Request(stop) => request_stop(stop),
    })
}

pub(in crate::domain_computation::primary_graph::conditional_operation) fn source_entity(
    record: RelationalBridgeRecordIdentityParts,
) -> EntityId {
    match record.record_ref() {
        RecordRef::Entity(entity) => entity,
        RecordRef::Relation(_) => EntityId::new(
            PartitionId(record.partition_id()),
            record.local_slot(),
            record.generation(),
        ),
    }
}

fn request_stop(stop: worth_execution::MapKernelStop) -> Denial {
    use crate::domain_computation::primary_graph::{
        WorthQueryManagedComputationCheckpointDenial as Stop,
        WorthQueryManagedComputationInterruption as Interrupted,
    };
    use crate::domain_computation::{
        WorthQueryProviderSessionControlStopKind as Control,
        WorthQueryProviderSessionDenialKind as Refusal,
    };
    let cause = match crate::domain_computation::primary_graph::application_contribution::execution_denial::checkpoint_denial(stop) {
            Stop::Interrupted(Interrupted::Cancelled) => Err(Control::Cancelled),
            Stop::Interrupted(Interrupted::DeadlineExceeded) => Err(Control::TimedOut),
            Stop::Resource(denial) => Ok(Refusal::ExecutionResource { denial, partition_identity: None, policy_ancestor: None }),
            Stop::NestedPatternStopped => Ok(Refusal::ExecutionNestedPatternStopped { partition_identity: None }),
        };
    Denial::from_kind_and_subject(
        Kind::ReadExecution(cause),
        "conditional commit watch request stopped",
    )
}
