//! A key scoped to its owner is rechecked at the exact head it commits to.
use super::*;
use worth_relational::facade::indexes::{
    DerivedIndexDefinition, DerivedIndexDiscardRequest, DerivedIndexId, DerivedIndexKind,
    RelatedEntityEndpoint, RelatedEntityOrderingDirection, RelatedEntityOrderingField,
};
use worth_relational::facade::mvcc::{
    BranchBoundRelationalTransaction, RelationalPublicationDenial, RelationalPublicationOutcome,
};
use worth_relational::facade::read::RelationalOwnedChildLookup;
use worth_relational::facade::transactions::RelationalExecutionDenialCause;
use worth_testkit_relational::aspect_storage::{
    aspect_field_locator,
    publications::{string_aspect_field_patch, string_aspect_value},
    AspectSchemaFixture,
};

const CHILD: KindId = KindId(1);

fn owned_by() -> KindId {
    AspectSchemaFixture::default().relation_kind_id
}

/// Every live edge's source is keyed by `summary.title` under its target.
fn install_owned_key(runtime: &RelationalRuntime) -> DerivedIndexId {
    runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "owned-summary-title".to_owned(),
            kind: DerivedIndexKind::RelatedEntityOrdering {
                relation_kind: owned_by(),
                parent_endpoint: RelatedEntityEndpoint::TargetParent,
                child_kind: CHILD,
                ordering: vec![RelatedEntityOrderingField::new(
                    aspect_field_locator(aspect_key("summary"), field_key("title")),
                    RelatedEntityOrderingDirection::Ascending,
                )],
            },
            branch_scoped: false,
            unique_entity_kind: Some(CHILD),
        })
        .unwrap()
        .index_id
}

fn owner(request: &ExecutionRequest<'_, '_>, runtime: &RelationalRuntime, key: &str) -> EntityId {
    let commit = commit_entity_with_summary(request, runtime, key, key, "owner").unwrap();
    let RecordRef::Entity(owner) = commit.changed_records[0] else {
        panic!("creation reports the created entity");
    };
    owner
}

fn stage_child(
    runtime: &RelationalRuntime,
    client_key: &str,
    title: &str,
    owner: EntityId,
) -> BranchBoundRelationalTransaction {
    let edge = MutationIntent::Create(CreateIntent::Relation(RelationSpec {
        partition_id: PartitionId::main(),
        kind_id: owned_by(),
        client_key: ClientKey::raw(format!("owns-{client_key}")),
        source: EntityReference::Created(CreatedEntityRef {
            partition_id: PartitionId::main(),
            kind_id: CHILD,
            client_key: ClientKey::raw(client_key),
        }),
        target: EntityReference::Existing(owner),
        fields: string_aspect_field_patch([]),
    }));
    let mut transaction = begin_main_transaction(runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new(client_key)
                .push(create_summary(CHILD, client_key, title, "child"))
                .push(edge),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .unwrap();
    transaction
}

#[test]
fn independently_validated_children_meet_on_their_owners_key_at_the_commit_head() {
    let host = serial_request();
    let request = &ExecutionRequest::serial(&host);
    let runtime = summary_runtime_with_kinds(None, false);
    install_owned_key(&runtime);
    let held = owner(request, &runtime, "held");
    let other = owner(request, &runtime, "other");

    let prepare = |client_key, owner| {
        let validated = stage_child(&runtime, client_key, "contested", owner)
            .validate(request, &runtime)
            .expect("no committed child holds the key yet");
        runtime
            .prepare_validated_proposal(request, validated)
            .unwrap()
    };
    let first = prepare("first", held);
    let second = prepare("second", held);
    let elsewhere = prepare("elsewhere", other);

    let publisher = runtime.publication_port();
    let RelationalPublicationOutcome::Performed(first) =
        publisher.compare_and_publish(request, first)
    else {
        panic!("the first child must move the branch head");
    };
    let first = runtime.settle_performed_publication(first).unwrap();
    let before = runtime_marker(&runtime);

    let outcome = publisher.compare_and_publish(request, second);
    let RelationalPublicationOutcome::Denied(RelationalPublicationDenial::UniqueFieldConflict(
        conflict,
    )) = outcome
    else {
        panic!("the second child must report the key its owner holds, got {outcome:?}");
    };
    assert!(
        matches!(
            &conflict.class,
            ConflictClass::OwnedKeyCollision { relation_kind_id, owner, key }
                if *relation_kind_id == owned_by()
                    && *owner == held
                    && *key == AspectValue::String(InternedString::Raw("contested".into()))
        ),
        "{conflict:?}"
    );
    // Under another owner the key is free: only the moved head stops it.
    let outcome = publisher.compare_and_publish(request, elsewhere);
    assert!(
        matches!(outcome, RelationalPublicationOutcome::Stale(_)),
        "{outcome:?}"
    );
    assert_runtime_marker_unchanged(&runtime, before);
    runtime
        .snapshots()
        .release_snapshot(&first.snapshot)
        .unwrap();
}

#[test]
fn a_committed_pin_distinguishes_an_empty_owned_key_index_from_a_discarded_one() {
    let host = serial_request();
    let request = &ExecutionRequest::serial(&host);
    let runtime = summary_runtime_with_kinds(None, true);
    let index = install_owned_key(&runtime);
    // Creating an owner of the other kind leaves the installed child index
    // authoritatively empty at the first commit.
    let other_kind = KindId(17);
    let result = stage_summary(&runtime, other_kind, "owner", "owner", "open")
        .commit(request, &runtime)
        .unwrap();
    let owner = result
        .created_entity(&CreatedEntityRef {
            partition_id: PartitionId::main(),
            kind_id: other_kind,
            client_key: ClientKey::raw("owner"),
        })
        .unwrap();
    let lookup = RelationalOwnedChildLookup {
        index,
        relation_kind: owned_by(),
        child_kind: CHILD,
        locator: &aspect_field_locator(aspect_key("summary"), field_key("title")),
        owner,
        key: &string_aspect_value("absent"),
    };
    let pin = || {
        runtime
            .read_truth()
            .pin_read_capability(&result.snapshot, &[index], request)
            .unwrap()
    };
    let empty = pin();
    assert_eq!(
        empty.lookup_owned_child(request, lookup).unwrap().child(),
        None
    );

    runtime
        .index_authority()
        .discard_generations(DerivedIndexDiscardRequest::all_bases(index))
        .unwrap();
    assert_eq!(
        pin().lookup_owned_child(request, lookup),
        Err(RelationalExecutionDenialCause::EquivalenceContractUnavailable)
    );
    assert_eq!(
        empty.lookup_owned_child(request, lookup).unwrap().child(),
        None
    );
    runtime
        .snapshots()
        .release_snapshot(&result.snapshot)
        .unwrap();
}
