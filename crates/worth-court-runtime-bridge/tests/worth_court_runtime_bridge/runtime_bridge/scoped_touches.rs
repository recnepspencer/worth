use std::{collections::BTreeMap, sync::Arc};
use worth_foundational::facade::{
    AspectBinding, AspectContract, AspectContractRevision, AspectIdentity, AspectKey, AspectValue,
    FieldKey, InternedString, ScalarAspectType,
};

use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    history::BranchId,
    identity::{EntityId, KindId, PartitionId},
    mvcc::{BranchBoundRelationalTransaction, RelationalTransactionIntent},
    publication::CommitTouchInterest,
    runtime::{RelationalRuntime, RelationalRuntimeApi},
    schema::{
        DeclaredAspectContractBinding, EntityKindRegistration, KindAspectContractDeclarations,
        RelationalSchemaRegistry, SchemaId, SchemaVersionId,
    },
    transactions::{
        planned_single_field_locator, AspectFieldPatch, CommitResult, CreateIntent,
        EntityMutationIntent, EntitySpec, MutationIntent, RecordRef, UpdateEntityFieldsIntent,
        WorkerIntentBatch,
    },
};

use worth_runtime_bridge::facade::*;

const FIRST_KIND: KindId = KindId(1);
const OTHER_KIND: KindId = KindId(2);

fn name_aspect() -> AspectKey {
    AspectKey::new("name").unwrap()
}

fn name_field() -> FieldKey {
    FieldKey::new("name").unwrap()
}

fn name_contract() -> AspectContract {
    AspectContract::scalar(
        name_aspect(),
        AspectIdentity(1),
        AspectContractRevision(1),
        ScalarAspectType::String,
    )
}

fn name_binding() -> AspectBinding {
    AspectBinding::EntityField {
        field: name_field(),
    }
}

fn setup() -> (Arc<RelationalRuntime>, RuntimeBridgeRelationalSource) {
    let registry = [(FIRST_KIND, "first"), (OTHER_KIND, "other")]
        .into_iter()
        .fold(
            RelationalSchemaRegistry::new(),
            |registry, (kind_id, name)| {
                registry
                    .register_entity_kind(EntityKindRegistration {
                        kind_id,
                        kind_name: name.into(),
                        schema_id: SchemaId("touch-court".into()),
                        schema_version_id: SchemaVersionId(1),
                        aspect_contract_declarations: KindAspectContractDeclarations::new(vec![
                            DeclaredAspectContractBinding {
                                binding: name_binding(),
                                contract: name_contract(),
                            },
                        ]),
                    })
                    .unwrap()
            },
        );
    let runtime = Arc::new(
        RelationalRuntimeApi::builder()
            .schema_registry(registry)
            .build()
            .unwrap(),
    );
    let source = RuntimeBridgeRelationalSource::for_graph_role(runtime.clone(), "model").unwrap();
    (runtime, source)
}

fn install_bridge(source: RuntimeBridgeRelationalSource) -> RuntimeBridge {
    let scope =
        TruthPatchScope::for_entity_field(MappingSelector::any(), name_aspect(), name_field());
    let snapshot = SnapshotReadContract::new(name_contract());
    RuntimeBridgeBuilder::new()
        .with_relational_source(source)
        .with_native_publications()
        .register_mapping(BridgeMappingRegistration::new(
            BridgeMappingId::from_stable_name("native-touch"),
            scope.clone(),
            snapshot.clone(),
            SignalInvalidationScope::from_stable_name("signal.name"),
            CoarseRoutingMode::Direct,
        ))
        .register_aspect_mapping(BridgeAspectRegistration::new(
            BridgeAspectRegistrationId::from_stable_name("native-touch-field"),
            scope,
            snapshot,
            TruthDeltaSurfaceKind::EntityField,
            SubscriptionSliceKind::SignalField,
            SliceWideningPolicy::Disallow,
        ))
        .build()
        .unwrap()
}

fn serial_request() -> worth_execution::SerialRequest {
    worth_execution::SerialRequest::from_policy(
        &BridgeExecutionPolicyBaseline::operational().request_policy(),
        worth_execution::CancellationToken::new(),
        None,
    )
}

fn begin(runtime: &RelationalRuntime) -> BranchBoundRelationalTransaction {
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap()
}

fn name_patch(value: &str) -> AspectFieldPatch {
    AspectFieldPatch::from(BTreeMap::from([(
        planned_single_field_locator(name_aspect(), name_field()),
        AspectValue::String(InternedString::Raw(value.into())),
    )]))
}

fn release(runtime: &RelationalRuntime, outcome: &CommitResult) {
    runtime
        .snapshots()
        .release_snapshot(&outcome.snapshot)
        .unwrap();
}

fn create(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    kind: KindId,
    name: &str,
) -> EntityId {
    let mut transaction = begin(runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new(name).push(MutationIntent::Create(CreateIntent::Entity(
                EntitySpec {
                    partition_id: PartitionId::main(),
                    kind_id: kind,
                    client_key: name.into(),
                    fields: name_patch(name),
                },
            ))),
            execution.allocation_policy(),
        )
        .unwrap();
    let outcome = transaction.commit(execution, runtime).unwrap();
    let entity = outcome
        .changed_records
        .iter()
        .find_map(|record| match record {
            RecordRef::Entity(entity) => Some(*entity),
            _ => None,
        })
        .unwrap();
    release(runtime, &outcome);
    entity
}

fn rename(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    entity: EntityId,
    name: &str,
) {
    let mut transaction = begin(runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new("rename").push(MutationIntent::Entity(
                EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                    entity_id: entity,
                    fields: name_patch(name).into(),
                }),
            )),
            execution.allocation_policy(),
        )
        .unwrap();
    let outcome = transaction.commit(execution, runtime).unwrap();
    release(runtime, &outcome);
}

fn delivery() -> BridgeLiveSubscriptionOptions {
    BridgeLiveSubscriptionOptions {
        coalescing: DeliveryCoalescing::BoundedBatch(16),
        backpressure: BackpressurePosture::OverflowMarker,
    }
}

#[test]
fn unrelated_entity_kind_receives_neither_wakes_nor_deliveries() {
    let (runtime, source) = setup();
    let bridge = install_bridge(source);
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let a = create(execution, &runtime, FIRST_KIND, "alpha");
    let b = create(execution, &runtime, OTHER_KIND, "beta");
    let branch = BranchId("main".into());
    let start = bridge.latest_touch_position().unwrap();
    let open = |kind| {
        let wake = Arc::new(BridgeLiveSubscriptionWake::default());
        let subscription = bridge
            .subscribe_scoped_publications(
                execution,
                BridgeScopedPublicationRequest {
                    branch: &branch,
                    after: start,
                    scope: BridgeLiveTouchScope::Scoped(CommitTouchInterest::EntityKind(kind)),
                    delivery: delivery(),
                    wake: Some(wake.clone()),
                },
            )
            .unwrap();
        (subscription, wake)
    };
    let (sub_a, wake_a) = open(FIRST_KIND);
    let (sub_b, wake_b) = open(OTHER_KIND);
    for i in 0..10 {
        rename(execution, &runtime, a, &format!("alpha-{i}"));
    }
    assert_eq!(wake_a.generation(), 10);
    assert_eq!(sub_a.consumer().read().unwrap().deliveries().len(), 10);
    assert_eq!(wake_b.generation(), 0);
    assert!(sub_b.consumer().read().is_none());

    rename(execution, &runtime, b, "beta-changed");
    assert_eq!(wake_a.generation(), 10);
    assert_eq!(wake_b.generation(), 1);
    let batch = sub_b.consumer().read().unwrap();
    assert_eq!(batch.deliveries().len(), 1);
    assert!(matches!(
        batch.deliveries()[0].cause(),
        BridgeLiveDeliveryCause::ScopedRelational { position, .. }
            if Some(*position) == bridge.latest_touch_position().unwrap()
    ));
}

#[test]
fn cursor_outside_touch_window_requires_refresh() {
    let (runtime, source) = setup();
    let bridge = install_bridge(source);
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let a = create(execution, &runtime, FIRST_KIND, "alpha");
    let from = bridge.latest_touch_position().unwrap();
    for i in 0..BRIDGE_LIVE_TOUCH_WINDOW_CAPACITY + 5 {
        rename(execution, &runtime, a, &format!("alpha-{i}"));
    }
    let branch = BranchId("main".into());
    let scope = BridgeLiveTouchScope::Scoped(CommitTouchInterest::EntityKind(FIRST_KIND));
    let observation = bridge
        .observe_scoped_touches_after(
            execution,
            BridgeScopedTouchRequest {
                branch: &branch,
                after: from,
                through: None,
                maximum_commits: 1,
                scope,
            },
        )
        .unwrap();
    assert!(observation.window_gap);
    assert!(observation.matched_commits().is_empty());
    assert_eq!(
        observation.through_position,
        bridge.latest_touch_position().unwrap()
    );

    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let subscription = bridge
        .subscribe_scoped_publications(
            execution,
            BridgeScopedPublicationRequest {
                branch: &branch,
                after: from,
                scope,
                delivery: delivery(),
                wake: Some(wake.clone()),
            },
        )
        .unwrap();
    let batch = subscription.consumer().read().unwrap();
    assert_eq!(wake.generation(), 1);
    assert_eq!(batch.deliveries().len(), 1);
    assert_eq!(
        batch.deliveries()[0].cause(),
        &BridgeLiveDeliveryCause::RefreshRequired {
            through: observation.through_position,
        }
    );
}

mod custody;
