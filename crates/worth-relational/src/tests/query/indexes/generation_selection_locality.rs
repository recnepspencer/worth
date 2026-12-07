use super::*;
use crate::facade::indexes::{BoundedEntityFieldLookupRequest, BoundedIndexParityMode};

#[test]
fn bounded_generation_selection_does_not_enumerate_retained_builds() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = runtime_with_index_field_aspects();
    let created = create_entity_outcome(execution, &runtime, "selected");
    let entity = changed_entities(&created)[0];
    let field = aspect_field_locator(aspect_key("name"), field_key("name"));
    let index = runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "entity.name.generation-locality".into(),
            kind: DerivedIndexKind::EntityField {
                field_locator: field.clone(),
            },
            branch_scoped: true,
            unique_entity_kind: None,
        })
        .expect("index fixture has identity capacity");
    let receipt = runtime
        .history()
        .immutable_commit_receipt(created.commit.commit_id)
        .unwrap();
    let snapshot = runtime
        .visibility_authority()
        .snapshot()
        .expect("current snapshot fixture is admitted");
    // Repeated cold rebuilds are real native publications. The measured action
    // is the unchanged bounded consumer, not index construction or graph history.
    for retained in 1..=1_000 {
        let build = runtime.index_authority().build_for_commit(
            execution,
            DerivedIndexBuildRequest {
                source_commit_id: receipt.commit_id,
                branch_id: receipt.branch_id.clone(),
                index_ids: vec![index.index_id],
            },
        );
        assert!(build.failed_indexes.is_empty());
        if ![100, 1_000].contains(&retained) {
            continue;
        }
        let before = runtime.index_access().generation_selection_counters();
        let selected = runtime
            .index_access()
            .read_published_generation_for_commit(execution, index.index_id, &receipt)
            .unwrap()
            .unwrap();
        let outcome = runtime
            .index_access()
            .execute_bounded_entity_field_lookup(
                BoundedEntityFieldLookupRequest::new(
                    snapshot.clone(),
                    index.index_id,
                    KindId(1),
                    field.clone(),
                    string_aspect_value("selected"),
                    1,
                )
                .unwrap(),
                BoundedIndexParityMode::Production,
                execution,
            )
            .unwrap();
        let after = runtime.index_access().generation_selection_counters();
        assert_eq!(
            outcome.generation_id(),
            Some(build.generations[0].generation_id)
        );
        assert_eq!(Some(selected.generation_id), outcome.generation_id());
        assert_eq!(outcome.candidate_entity_ids(), &[entity]);
        assert_eq!(
            after.generation_payload_reads - before.generation_payload_reads,
            2
        );
        assert_eq!(
            after.history_inventory_entries - before.history_inventory_entries,
            0
        );
    }
}
