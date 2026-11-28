use super::*;
use crate::branch::AdmittedRelationalBranchBasis;
use crate::facade::identity::EntityId;
use crate::facade::indexes::{
    BoundedIndexParityMode, BoundedRelatedEntityOrderedLookupDenialKind,
    BoundedRelatedEntityOrderedLookupRequest, DerivedIndexDiscardDenial,
    DerivedIndexDiscardRequest, DerivedIndexEntries, RelatedEntityEndpoint,
    RelatedEntityOrderingDirection, RelatedEntityOrderingField,
};

mod checkpoint;

#[test]
fn definition_inventory_matches_the_exact_unique_entity_kind() {
    let runtime = certification_index_runtime();
    let expected = DerivedIndexDefinition {
        index_id: DerivedIndexId(0),
        name: "unique.name".into(),
        kind: DerivedIndexKind::EntityField {
            field_locator: aspect_field_locator(aspect_key("name"), field_key("name")),
        },
        branch_scoped: false,
        unique_entity_kind: Some(KindId(1)),
    };
    let installed = runtime.index_authority().register(expected.clone()).unwrap();
    let inventory = runtime.index_access();
    assert_eq!(inventory.matching_definition(&expected), Some(installed));
    for unique_entity_kind in [None, Some(KindId(2))] {
        let other = DerivedIndexDefinition {
            unique_entity_kind,
            ..expected.clone()
        };
        assert_eq!(inventory.matching_definition(&other), None);
    }
}

struct OrderingFixture {
    runtime: RelationalRuntime,
    index: DerivedIndexDefinition,
    parent: EntityId,
    expected: Vec<EntityId>,
}

impl OrderingFixture {
    fn new(execution: &worth_execution::ExecutionRequest<'_, '_>) -> Self {
        let runtime = certification_index_runtime();
        let parent = changed_entities(&create_entity_outcome(execution, &runtime, "parent"))[0];
        let alpha_one = changed_entities(&create_entity_outcome(execution, &runtime, "alpha"))[0];
        let beta = changed_entities(&create_entity_outcome(execution, &runtime, "beta"))[0];
        let alpha_two = changed_entities(&create_entity_outcome(execution, &runtime, "alpha"))[0];
        for child in [beta, alpha_two, alpha_one] {
            create_relation_outcome(execution, &runtime, parent, child, "owns");
        }
        let index = runtime
            .index_authority()
            .register(DerivedIndexDefinition {
                index_id: DerivedIndexId(0),
                name: "discard.owns.child-name".into(),
                kind: DerivedIndexKind::RelatedEntityOrdering {
                    relation_kind: KindId(2),
                    parent_endpoint: RelatedEntityEndpoint::SourceParent,
                    child_kind: KindId(1),
                    ordering: vec![RelatedEntityOrderingField::new(
                        aspect_field_locator(aspect_key("name"), field_key("name")),
                        RelatedEntityOrderingDirection::Ascending,
                    )],
                },
                branch_scoped: true,
                unique_entity_kind: None,
            })
            .expect("index fixture has identity capacity");
        let mut expected = vec![alpha_one, alpha_two];
        expected.sort();
        expected.push(beta);
        Self {
            runtime,
            index,
            parent,
            expected,
        }
    }

    fn basis(&self) -> AdmittedRelationalBranchBasis {
        self.runtime
            .observe_branch(&self.runtime.main_branch_identity())
            .unwrap()
            .1
    }

    fn request(&self, basis: &AdmittedRelationalBranchBasis) -> DerivedIndexBuildRequest {
        let observation = basis.observation();
        DerivedIndexBuildRequest {
            source_commit_id: observation.commit_id().unwrap(),
            branch_id: observation.identity().branch_id().clone(),
            index_ids: vec![self.index.index_id],
        }
    }

    fn assert_cold(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &crate::snapshots::data::SnapshotHandle,
    ) {
        let denial = self
            .runtime
            .index_access()
            .execute_bounded_related_entity_ordered_lookup(
                BoundedRelatedEntityOrderedLookupRequest::new(
                    snapshot.clone(),
                    self.index.index_id,
                    self.parent,
                    KindId(1),
                    None,
                    3,
                )
                .unwrap(),
                BoundedIndexParityMode::Certification,
                execution,
            )
            .unwrap_err();
        assert_eq!(
            denial.kind(),
            BoundedRelatedEntityOrderedLookupDenialKind::ExactGenerationUnavailable
        );
    }
}

#[test]
fn discard_all_bases_keeps_readers_and_rebuilds_complete_ordered_content() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = OrderingFixture::new(execution);
    let runtime = &fixture.runtime;
    let historical = fixture.basis();
    let historical_snapshot = runtime
        .snapshots()
        .snapshot_for_observation(&historical.observation())
        .unwrap();
    let old = runtime.index_authority().build_for_basis(
        execution,
        fixture.request(&historical),
        &historical,
    );
    assert!(old.failed_indexes.is_empty());
    let retained = runtime
        .index_access()
        .read_published_generation_for_observation(
            execution,
            fixture.index.index_id,
            &historical.observation(),
        )
        .unwrap()
        .unwrap();
    let weak = Arc::downgrade(&retained);
    let sibling = create_branch_from_main(runtime, "discard-sibling");
    let (_, sibling_basis) = runtime
        .observe_branch(&runtime.branch_identity(&sibling).unwrap())
        .unwrap();
    let sibling_build = runtime.index_authority().build_for_basis(
        execution,
        fixture.request(&sibling_basis),
        &sibling_basis,
    );
    assert!(sibling_build.failed_indexes.is_empty());
    create_entity_outcome(execution, runtime, "unrelated-new-record");
    let current = fixture.basis();
    let current_snapshot = runtime
        .snapshots()
        .snapshot_for_observation(&current.observation())
        .unwrap();
    let built =
        runtime
            .index_authority()
            .build_for_basis(execution, fixture.request(&current), &current);
    assert!(built.failed_indexes.is_empty());
    let unrelated = runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "discard.unrelated.name".into(),
            kind: DerivedIndexKind::EntityField {
                field_locator: aspect_field_locator(aspect_key("name"), field_key("name")),
            },
            branch_scoped: false,
            unique_entity_kind: None,
        })
        .expect("index fixture has identity capacity");
    let mut unrelated_request = fixture.request(&current);
    unrelated_request.index_ids = vec![unrelated.index_id];
    let unrelated_build =
        runtime
            .index_authority()
            .build_for_basis(execution, unrelated_request, &current);
    let untouched = runtime
        .index_access()
        .read_latest_generation(execution, unrelated.index_id, &BranchId("main".into()))
        .unwrap()
        .unwrap();
    assert_eq!(unrelated_build.generations.len(), 1);
    let selected_count = runtime
        .index_access()
        .generations_snapshot()
        .iter()
        .filter(|generation| generation.index_id == fixture.index.index_id)
        .count();
    assert!(
        selected_count >= 3,
        "current, historical and sibling generations exist"
    );

    let before = runtime.current_version_id();
    let discarded = runtime
        .index_authority()
        .discard_generations(DerivedIndexDiscardRequest::all_bases(
            fixture.index.index_id,
        ))
        .unwrap();
    assert_eq!(discarded.index_id(), fixture.index.index_id);
    assert_eq!(discarded.removed_generation_count(), selected_count);
    assert!(runtime
        .index_access()
        .generations_snapshot()
        .iter()
        .all(|generation| generation.index_id != fixture.index.index_id));
    assert_eq!(runtime.current_version_id(), before);
    assert_eq!(
        runtime.index_access().matching_definition(&fixture.index),
        Some(fixture.index.clone())
    );
    for basis in [&historical, &sibling_basis, &current] {
        assert!(runtime
            .index_access()
            .read_published_generation_for_observation(
                execution,
                fixture.index.index_id,
                &basis.observation()
            )
            .unwrap()
            .is_none());
    }
    for branch in [BranchId("main".into()), sibling] {
        assert!(runtime
            .index_access()
            .read_latest_generation(execution, fixture.index.index_id, &branch)
            .unwrap()
            .is_none());
    }
    fixture.assert_cold(execution, &historical_snapshot);
    fixture.assert_cold(execution, &current_snapshot);
    let DerivedIndexEntries::RelatedEntityOrdering(entries) = &retained.entries else {
        panic!("ordering")
    };
    assert_eq!(entries.get(&fixture.parent).unwrap().len(), 3);
    assert!(weak.upgrade().is_some());
    assert!(Arc::ptr_eq(
        &untouched,
        &runtime
            .index_access()
            .read_latest_generation(execution, unrelated.index_id, &BranchId("main".into()))
            .unwrap()
            .unwrap()
    ));

    let lease = test_execution_lease();
    let cancellation = worth_execution::CancellationSource::new();
    let stopped = lease.controlled_child(cancellation.token(), None);
    cancellation.cancel();
    let refused = runtime.index_authority().build_for_basis(
        &worth_execution::ExecutionRequest::leased(&stopped),
        fixture.request(&current),
        &current,
    );
    assert!(refused.generations.is_empty());
    assert_eq!(refused.failed_indexes, vec![fixture.index.index_id]);
    assert!(refused.basis_denial.is_none());
    assert_eq!(
        refused.execution_denial.unwrap().kind,
        crate::facade::indexes::DerivedIndexExecutionDenialKind::Cause(
            crate::facade::indexes::RelationalExecutionDenialCause::Cancelled
        )
    );
    fixture.assert_cold(execution, &current_snapshot);
    assert_eq!(runtime.current_version_id(), before);
    let rebuilt = runtime.index_authority().build_for_basis(
        &worth_execution::ExecutionRequest::leased(&lease),
        fixture.request(&current),
        &current,
    );
    assert!(rebuilt.failed_indexes.is_empty());
    assert!(rebuilt.execution_denial.is_none());
    assert_eq!(rebuilt.generations[0].entries, built.generations[0].entries);
    assert!(rebuilt.generations[0].generation_id > built.generations[0].generation_id);
    let page = runtime
        .index_access()
        .execute_bounded_related_entity_ordered_lookup(
            BoundedRelatedEntityOrderedLookupRequest::new(
                current_snapshot.clone(),
                fixture.index.index_id,
                fixture.parent,
                KindId(1),
                None,
                3,
            )
            .unwrap(),
            BoundedIndexParityMode::Certification,
            execution,
        )
        .unwrap();
    assert_eq!(page.child_entity_ids(), fixture.expected);
    assert!(!page.has_more());
    let old_generation = runtime
        .index_access()
        .execute_bounded_related_entity_ordered_lookup(
            BoundedRelatedEntityOrderedLookupRequest::new(
                current_snapshot,
                fixture.index.index_id,
                fixture.parent,
                KindId(1),
                None,
                3,
            )
            .unwrap()
            .expect_generation(built.generations[0].generation_id),
            BoundedIndexParityMode::Production,
            execution,
        )
        .unwrap_err();
    assert_eq!(
        old_generation.kind(),
        BoundedRelatedEntityOrderedLookupDenialKind::ExpectedGenerationMismatch
    );
    drop(retained);
    assert!(
        weak.upgrade().is_none(),
        "catalog no longer retains the generation Arc; entry backing may still be shared"
    );
}

#[test]
fn discard_requires_installed_definition_and_empty_discard_is_idempotent() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let fixture = OrderingFixture::new(execution);
    let authority = fixture.runtime.index_authority();
    let missing = DerivedIndexId(fixture.index.index_id.0 + 1);
    assert_eq!(
        authority.discard_generations(DerivedIndexDiscardRequest::all_bases(missing)),
        Err(DerivedIndexDiscardDenial::IndexNotInstalled { index_id: missing })
    );
    for _ in 0..2 {
        assert_eq!(
            authority
                .discard_generations(DerivedIndexDiscardRequest::all_bases(
                    fixture.index.index_id
                ))
                .unwrap()
                .removed_generation_count(),
            0
        );
    }
}
