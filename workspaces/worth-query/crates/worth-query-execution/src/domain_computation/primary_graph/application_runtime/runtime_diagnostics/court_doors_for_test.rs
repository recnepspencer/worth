//! Qualify Home diagnostics with an exact route on the original installed owners.
use super::*;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_relational::facade::transactions::RecordRef;
use worth_runtime_bridge::facade::{
    BridgeAspectRegistration, BridgeAspectRegistrationId, BridgeCommittedPatchItem,
    BridgeMappingId, BridgeMappingRegistration, CoarseRoutingMode, MappingSelector,
    SignalInvalidationScope, SliceWideningPolicy, SnapshotReadContract, SubscriptionSliceKind,
    TruthCommitIdentity, TruthDeltaSurfaceKind, TruthPatchScope, TruthPatchTargetSelector,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Admit exact routes for the fixture's committed Native targets.
    #[doc(hidden)]
    pub fn route_committed_head_for_test(&self) -> usize {
        self.with_funded_host_advancement(
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            |phase| {
                let selected = self.on_branch(self.current_world()).select(&phase).unwrap();
                let observation = selected.product().relational_basis().observation();
                let commit = observation.commit_id().unwrap();
                let runtime = &self.inner.runtime;
                let execution =
                    execution_request_for(&phase, runtime.product_runtime_ref()).unwrap();
                let bridge = runtime.bridge_ref().ordinary();
                let request = TruthCommitIdentity::relational(commit);
                let patch = bridge
                    .ingest_committed_patch(request.clone().into(), execution)
                    .unwrap();
                let items = patch.patch_body().canonical_items();
                assert!(!items.is_empty(), "the court commits an aspect change");
                let graph = runtime.primary_graph().unwrap();
                let contracts = graph.with_runtime(&execution, |relational| {
                    let configuration = relational.config();
                    items
                        .iter()
                        .map(|item| {
                            snapshot_read_contract(
                                &configuration.schema.registry,
                                relational,
                                &execution,
                                &observation,
                                item,
                            )
                        })
                        .collect::<Vec<_>>()
                });
                let mut mappings = Vec::new();
                let mut aspects = Vec::new();
                let mut scopes = std::collections::BTreeSet::new();
                for (item, read) in items.iter().zip(contracts) {
                    let (target, slice) = match item.surface_kind() {
                        TruthDeltaSurfaceKind::AuthoritativeAspect => (
                            TruthPatchTargetSelector::authoritative_aspect(),
                            SubscriptionSliceKind::SignalAspect,
                        ),
                        TruthDeltaSurfaceKind::EntityField => (
                            TruthPatchTargetSelector::entity_field_path(
                                item.field_locator().unwrap().field_path().clone(),
                            ),
                            SubscriptionSliceKind::SignalField,
                        ),
                        TruthDeltaSurfaceKind::LifecycleTransition => (
                            TruthPatchTargetSelector::lifecycle_transition(),
                            SubscriptionSliceKind::SignalLifecycle,
                        ),
                        surface => panic!("unexpected fixture surface {surface:?}"),
                    };
                    let scope = TruthPatchScope::for_target(
                        MappingSelector::exact(item.entity_identity().into_owned()),
                        item.aspect_key().clone(),
                        target,
                    );
                    if !scopes.insert(scope.clone()) {
                        continue;
                    }
                    let id = format!("court.home.{}", mappings.len());
                    mappings.push(BridgeMappingRegistration::new(
                        BridgeMappingId::from_stable_name(id.clone()),
                        scope.clone(),
                        read.clone(),
                        SignalInvalidationScope::from_stable_name(id.clone()),
                        CoarseRoutingMode::Direct,
                    ));
                    aspects.push(BridgeAspectRegistration::new(
                        BridgeAspectRegistrationId::from_stable_name(id),
                        scope,
                        read,
                        item.surface_kind(),
                        slice,
                        SliceWideningPolicy::Disallow,
                    ));
                }
                let route = bridge
                    .with_uninstalled_home_program_mappings(mappings, aspects)
                    .unwrap();
                route.route(request, execution).unwrap();
                bridge.diagnostics().route_records().len()
            },
        )
        .unwrap()
    }
}

fn snapshot_read_contract(
    registry: &worth_relational::facade::schema::RelationalSchemaRegistry,
    relational: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    observation: &worth_relational::facade::branch::RelationalBranchObservation,
    item: &BridgeCommittedPatchItem,
) -> SnapshotReadContract {
    let declarations = match item
        .relational_record_identity_parts()
        .unwrap()
        .record_ref()
    {
        RecordRef::Entity(id) => {
            let record = relational
                .entity_record_at_observation(execution, observation, id)
                .unwrap()
                .unwrap();
            &registry
                .entity_registration(record.kind.kind_id)
                .unwrap()
                .aspect_contract_declarations
        }
        RecordRef::Relation(id) => {
            let record = relational
                .relation_record_at_observation(execution, observation, id)
                .unwrap()
                .unwrap();
            &registry
                .relation_registration(record.kind.kind_id)
                .unwrap()
                .aspect_contract_declarations
        }
    };
    let binding = declarations
        .aspects
        .iter()
        .find(|binding| binding.aspect_key() == *item.aspect_key())
        .unwrap_or_else(|| panic!("missing installed Native contract for {item:?}"));
    SnapshotReadContract::new(binding.contract.clone())
}
