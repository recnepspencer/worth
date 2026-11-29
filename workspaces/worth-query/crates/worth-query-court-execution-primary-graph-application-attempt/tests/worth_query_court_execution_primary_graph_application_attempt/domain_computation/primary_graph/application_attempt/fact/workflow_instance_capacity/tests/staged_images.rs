//! Committed and applied comparisons of the same decision facts.
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::{AggregateDefinitionIdentity, AspectIdentity, RelationDirection};
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::{
    aggregate_observation::{AggregateObservation, AggregateQuery, selection::AggregateSelection},
    application_attempt::fact::WorthQueryApplicationObservedFact,
    derived_source::{DerivedSourceObservation, DerivedSourceQuery},
};
use worth_relational::facade::{
    config::{CascadeDeletePolicy, CrossContextPolicy},
    identity::{EntityId, KindId, PartitionId},
    mvcc::RelationalTransactionIntent,
    runtime::{RelationalRuntime, RelationalRuntimeApi},
    schema::*,
    snapshots::SnapshotHandle,
    symbols::ClientKey,
    transactions::*,
};

const NODE: KindId = KindId::new(1);
const LINK: KindId = KindId::new(2);
const DEFINITION: AggregateDefinitionIdentity = AggregateDefinitionIdentity::from_bytes([7; 32]);

#[test]
fn staged_link_changes_workflow_capacity_aggregate_and_derived_source() {
    let cancellation = CancellationSource::new();
    let host =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), cancellation.token(), None);
    let execution = &ExecutionRequest::serial(&host);
    let (runtime, derived) = runtime();
    let (before, [anchor, member]) = birth(&runtime, execution);
    let pin = runtime
        .read_truth()
        .pin_read_capability(&before, &[], execution)
        .unwrap();
    let aggregate = AggregateObservation::read(
        &pin,
        execution,
        AggregateQuery {
            allocation: None,
            subject: "component",
            entity_kind: NODE,
            selection: AggregateSelection::ComponentDefinition(DEFINITION),
            member: anchor,
            maximum_work: None,
            control: None,
        },
    )
    .unwrap();
    assert_eq!(aggregate.native().len(), 1);
    let derived = execution
        .run_native_with_checkpoint(|context| {
            DerivedSourceObservation::read_projected(
                &pin,
                (&before).into(),
                execution,
                DerivedSourceQuery {
                    relation: "derived-links",
                    definition: &derived,
                    root: anchor,
                    direction: RelationDirection::Forward,
                    control: None,
                },
                context,
            )
        })
        .unwrap()
        .0
        .unwrap();
    let component = worth_query_execution::court_doors_for_test::domain_computation::primary_graph::component_selection::ComponentSelection::from_native_aggregate_for_test(
        execution, &pin, std::sync::Arc::clone(&aggregate), KindId::new(5),
    ).unwrap().unwrap();
    let facts = [
        WorthQueryApplicationObservedFact::WorkflowInstanceCapacity {
            relation_kind: LINK,
            lineage: member,
            maximum_instances: 2,
            instances: Vec::new(),
        },
        WorthQueryApplicationObservedFact::ComponentSelection {
            observation: std::sync::Arc::new(component),
        },
        WorthQueryApplicationObservedFact::Aggregate {
            observation: aggregate,
        },
        WorthQueryApplicationObservedFact::DerivedSource {
            observation: derived,
        },
    ];
    let basis = runtime
        .admit_branch_basis(&runtime.main_branch_identity())
        .unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    let batch = WorkerIntentBatch::new("staged-link").push(MutationIntent::Create(
        CreateIntent::Relation(RelationSpec {
            partition_id: PartitionId::main(),
            kind_id: LINK,
            client_key: ClientKey::raw("link"),
            source: EntityReference::Existing(anchor),
            target: EntityReference::Existing(member),
            fields: Default::default(),
        }),
    ));
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    runtime
        .with_validated_staged_read(execution, &mut transaction, &mut |applied| {
            for fact in &facts {
                assert!(
                    fact.comparison_in_image(&runtime, execution, &before, None)
                        .unwrap(),
                    "{fact:?}"
                );
                assert!(
                    !fact
                        .comparison_in_image(&runtime, execution, &before, Some(applied))
                        .unwrap(),
                    "{fact:?}"
                );
                assert!(
                    fact.remains_equal_in_image(&runtime, execution, &before, None)
                        .unwrap(),
                    "{fact:?}"
                );
                assert!(
                    !fact
                        .remains_equal_in_image(&runtime, execution, &before, Some(applied))
                        .unwrap(),
                    "{fact:?}"
                );
            }
        })
        .unwrap();
}

#[test]
fn coupled_support_changes_when_the_final_writer_retires_the_aggregate_anchor() {
    let cancellation = CancellationSource::new();
    let host =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), cancellation.token(), None);
    let execution = &ExecutionRequest::serial(&host);
    let (runtime, _) = runtime();
    let (before, [anchor, other]) = birth(&runtime, execution);
    let pin = runtime
        .read_truth()
        .pin_read_capability(&before, &[], execution)
        .unwrap();
    let aggregate = AggregateObservation::read(
        &pin,
        execution,
        AggregateQuery {
            allocation: None,
            subject: "component",
            entity_kind: NODE,
            selection: AggregateSelection::ComponentDefinition(DEFINITION),
            member: anchor,
            maximum_work: None,
            control: None,
        },
    )
    .unwrap();
    let fact = WorthQueryApplicationObservedFact::Aggregate {
        observation: aggregate,
    };
    let basis = runtime
        .admit_branch_basis(&runtime.main_branch_identity())
        .unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    let delete = |entity_id| {
        MutationIntent::Entity(EntityMutationIntent::Delete(DeleteEntityIntent {
            entity_id,
        }))
    };
    transaction
        .push_batch(
            WorkerIntentBatch::new("earlier-writer").push(delete(other)),
            execution.allocation_policy(),
        )
        .unwrap();
    let mut after_own = None;
    runtime
        .with_validated_staged_read(execution, &mut transaction, &mut |pin| {
            after_own = Some(pin.clone());
        })
        .unwrap();
    let after_own = after_own.unwrap();
    assert!(fact
        .support_equal_after_own_effect(execution, &runtime, &before, &after_own, &after_own)
        .unwrap());

    transaction
        .push_batch(
            WorkerIntentBatch::new("later-writer").push(delete(anchor)),
            execution.allocation_policy(),
        )
        .unwrap();
    runtime
        .with_validated_staged_read(execution, &mut transaction, &mut |complete| {
            assert!(!fact
                .support_equal_after_own_effect(execution, &runtime, &before, &after_own, complete)
                .unwrap());
        })
        .unwrap();
}

#[test]
fn verification_refuses_memo_growth_before_retaining_the_aggregate() {
    use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::source_read_verification::SourceReadVerification;
    let cancellation = CancellationSource::new();
    let host =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), cancellation.token(), None);
    let execution = &ExecutionRequest::serial(&host);
    let (runtime, _) = runtime();
    let (before, [anchor, _]) = birth(&runtime, execution);
    let pin = runtime
        .read_truth()
        .pin_read_capability(&before, &[], execution)
        .unwrap();
    let aggregate = AggregateObservation::read(
        &pin,
        execution,
        AggregateQuery {
            allocation: None,
            subject: "component",
            entity_kind: NODE,
            selection: AggregateSelection::ComponentDefinition(DEFINITION),
            member: anchor,
            maximum_work: None,
            control: None,
        },
    )
    .unwrap();
    let mut verification = SourceReadVerification::open(&runtime, execution, &before).unwrap();
    let memory = SerialMemoryBudget::new(Some(1));
    let tight = SerialRequest::from_memory(memory.clone(), cancellation.token(), None);
    let tight = ExecutionRequest::serial(&tight);
    let retained = std::sync::Arc::strong_count(&aggregate);
    let refusal = verification
        .check_aggregate(&aggregate, &tight, None)
        .unwrap_err();
    use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::fact::source_currentness::WorthQuerySourceCurrentnessFailure;
    assert!(
        matches!(
            refusal,
            WorthQuerySourceCurrentnessFailure::Execution(cause)
                if matches!(cause.as_request_denial(), Some(worth_execution::WorkCeilingDenial::Admission(worth_execution::LeaseDenial::MemoryExhausted(_))))
        ),
        "{refusal:?}"
    );
    assert_eq!(std::sync::Arc::strong_count(&aggregate), retained);
    assert_eq!(memory.available_memory_bytes(), Some(1));
    assert!(verification
        .check_aggregate(&aggregate, execution, None)
        .unwrap());
}

fn runtime() -> (RelationalRuntime, DerivedRelationHandle) {
    let schema = SchemaId("staged-fact-comparison".to_owned());
    let version = SchemaVersionId(1);
    let registry = RelationalSchemaRegistry::new()
        .register_entity_kind(EntityKindRegistration {
            kind_id: NODE,
            kind_name: "node".into(),
            schema_id: schema.clone(),
            schema_version_id: version,
            aspect_contract_declarations: Default::default(),
        })
        .unwrap()
        .register_relation_kind(RelationKindRegistration {
            kind_id: LINK,
            kind_name: "link".into(),
            schema_id: schema.clone(),
            schema_version_id: version,
            cross_context_policy: CrossContextPolicy::AllowExplicit,
            cascade_delete_policy: CascadeDeletePolicy::CascadeDeleteRelations,
            aspect_contract_declarations: Default::default(),
            relation_integrity: RelationIntegrityDeclarations::new(
                vec![EndpointKindContractDeclaration {
                    contract_id: "link-endpoints".into(),
                    allowed_source_kinds: vec![NODE],
                    allowed_target_kinds: vec![NODE],
                    self_edges_allowed: false,
                    cross_context_policy: CrossContextPolicy::AllowExplicit,
                }],
                vec![],
                vec![],
                vec![],
                vec![],
            ),
        })
        .unwrap();
    let descriptor = AggregateIdentityContractDeclaration {
        definition: DEFINITION,
        source: AggregateIdentitySource::Components {
            relations: vec![LINK],
        },
        member_kind: NODE,
        membership_kind: KindId::new(5),
        storage: AggregateIdentityStorage {
            aggregate_kind: KindId::new(3),
            lineage_kind: KindId::new(4),
            aggregate_aspect: AspectIdentity(3001),
            lineage_aspect: AspectIdentity(3002),
            projected: None,
        },
    };
    let registry =
        register_aggregate_identity_storage(registry, &schema, version, descriptor.storage)
            .unwrap();
    let identity = DerivedRelationIdentity {
        schema: schema.clone(),
        version,
        name: "derived-links".into(),
    };
    let registry = register_aggregate_membership(registry, &schema, version, descriptor)
        .unwrap()
        .register_derived_relations(vec![DerivedRelationDefinitionParts {
            identity: identity.clone(),
            from: NODE.into(),
            to: NODE.into(),
            nodes: vec![DerivedRelationNode::Stored {
                relation: LINK,
                from: NODE,
                to: NODE,
            }],
            laws: None,
        }])
        .unwrap();
    let derived = registry.derived_relation(&identity).unwrap();
    let runtime = RelationalRuntimeApi::builder()
        .schema_registry(registry)
        .build()
        .unwrap();
    (runtime, derived)
}

fn birth(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) -> (SnapshotHandle, [EntityId; 2]) {
    let basis = runtime
        .admit_branch_basis(&runtime.main_branch_identity())
        .unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    let records = ["anchor", "member"].map(|key| CreatedEntityRef {
        partition_id: PartitionId::main(),
        kind_id: NODE,
        client_key: ClientKey::raw(key),
    });
    let batch = records
        .iter()
        .fold(WorkerIntentBatch::new("birth"), |batch, record| {
            batch.push(MutationIntent::Create(CreateIntent::Entity(EntitySpec {
                partition_id: record.partition_id,
                kind_id: record.kind_id,
                client_key: record.client_key.clone(),
                fields: Default::default(),
            })))
        });
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    let result = transaction.commit(execution, runtime).unwrap();
    let entities = records.map(|record| result.created_entity(&record).unwrap());
    (result.snapshot.clone(), entities)
}
