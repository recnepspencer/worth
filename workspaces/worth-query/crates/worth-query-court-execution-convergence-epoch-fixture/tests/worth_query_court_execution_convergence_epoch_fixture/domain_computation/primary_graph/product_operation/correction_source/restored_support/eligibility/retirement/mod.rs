//! The receiving comparison consumes real retirement metadata at both roots.
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution::facade::domain_computation::WorthQueryCorrectionDerivationDenial as Denial;
use worth_execution::ExecutionRequest;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_attempt::fact::WorthQueryApplicationObservedFact as Fact;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_checkpoint::facts::payload::FactPayload;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::product_operation::correction_source::restored_support::eligibility::compare;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::world_installation::installed_authorization_world;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::live_scope;
use worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::product_publication::publish_relational_mutation;
use worth_query_execution::facade::domain_computation::WorthQueryPrincipalResolutionMode;
use std::num::NonZeroUsize;
use worth_relational::facade::history::RelationalAuthoredWritePageLimits;
use worth_relational::facade::history::RelationalAuthoredWriteScope;
use worth_relational::facade::history::RelationalAuthoredWriteSelector;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::identity::KindId;
use worth_relational::facade::identity::VersionId;
use worth_relational::facade::transactions::DeleteEntityIntent;
use worth_relational::facade::transactions::EntityMutationIntent;
use worth_relational::facade::transactions::MutationIntent;
use worth_relational::facade::transactions::RecordRef;
use worth_relational::facade::transactions::WorkerIntentBatch;

pub fn payload(fact: Fact) -> FactPayload {
    std::sync::Arc::<[Fact]>::from(vec![fact]).into()
}

#[test]
fn paired_retirement_support_checks_original_and_target_exact_metadata() {
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    world.application.with_host_advancement(|phase| {
        let execution = phase.borrowed_request_for_test();
        let host = phase.test_host_request_for_test();
        let custody = host.phase_for_application_for_test(&world.application);
        let before = world.selected_product(&host);
        let entity = before.resolve_entity(
            &custody, select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountIdentity"), "account-2".into(), &live_scope(),
            WorthQueryPrincipalResolutionMode::Ordinary,
        ).unwrap().entity_id_for_test();
        let other = before.resolve_entity(
            &custody, select_field::<_, _, _, String, _, _>(worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::ExecutionRecords, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::Account, worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::AccountPolicy, "AccountIdentity"), "account-1".into(), &live_scope(),
            WorthQueryPrincipalResolutionMode::Ordinary,
        ).unwrap().entity_id_for_test();
        let delete = |entity| WorkerIntentBatch::new("retirement-support").push(
            MutationIntent::Entity(EntityMutationIntent::Delete(DeleteEntityIntent { entity_id: entity }))
        );
        publish_relational_mutation(&execution, &world, delete(entity));
        let original = world.selected_product(&host);
        let graph = (*world.application.runtime_for_test()).primary_graph_for_test().unwrap();
        let fact = graph.integration_handle_for_test().with_runtime(&execution, |runtime| {
            let view = runtime.read_truth().project_snapshot(original.application_basis_for_test().snapshot_handle()).unwrap();
            let retired = view.read_entity_retirement(&execution, entity).unwrap().unwrap();
            assert_eq!(retired.entity_id(), entity);
            Fact::RetiredOutputEntity {
                entity_id: entity, kind: retired.kind_id(),
                created_at: retired.created_at_version(), deleted_at: retired.deleted_at_version(),
                read_locator: Fact::Entity { entity_id: entity, kind: retired.kind_id() }.locator_identity_for_test(),
            }
        });
        // A real unrelated lifecycle publication moves the selected head but
        // does not mutate this full-GEN retirement tuple.
        publish_relational_mutation(&execution, &world, delete(other));
        let target = world.selected_product(&host);
        graph.integration_handle_for_test().with_runtime(&execution, |runtime| {
            let before_snapshot = before.application_basis_for_test().snapshot_handle();
            let original_snapshot = original.application_basis_for_test().snapshot_handle();
            let target_snapshot = target.application_basis_for_test().snapshot_handle();
            let original_basis = original.product().relational_basis_for_test();
            let target_basis = target.product().relational_basis_for_test();
            let target_commit = target_basis.observation().commit_id().unwrap();
            let limits = || RelationalAuthoredWritePageLimits {
                maximum_entries: NonZeroUsize::MIN,
                maximum_source_visits: NonZeroUsize::MIN,
                maximum_owned_bytes: NonZeroUsize::new(usize::MAX).unwrap(),
            };
            let original_view = runtime.read_truth().project_snapshot(original_snapshot).unwrap();
            let target_view = runtime.read_truth().project_snapshot(target_snapshot).unwrap();
            let facts = payload(fact.clone());
            let selection = worth_query_execution::court_doors_for_test::domain_computation::primary_graph::product_operation::correction_source::restored_support::overlap::select(execution, &facts, runtime, &original_view, &target_view).unwrap();
            let keys = (*selection.keys_for_test()).iter().cloned().collect::<Vec<_>>();
            assert_eq!(keys, [RelationalAuthoredWriteSelector::Record {
                record: RecordRef::Entity(entity), scope: RelationalAuthoredWriteScope::Lifecycle,
            }]);
            let selected = runtime.select_exact_commit(&target_basis.observation(), target_commit)
                .into_outcome().unwrap();
            let mut cursor = runtime.authored_write_history_cursor(
                execution, original_basis, selected, &keys,
            ).unwrap();
            let page = cursor.next_page(runtime, execution, limits()).unwrap();
            assert!(page.is_complete());
            assert_eq!(page.entries().count(), 0, "the unrelated entity is not the retired output");
            let selected = runtime.select_exact_commit(&target_basis.observation(), target_commit)
                .into_outcome().unwrap();
            let mut crossing_retirement = runtime.authored_write_history_cursor(
                execution, before.product().relational_basis_for_test(), selected, &keys,
            ).unwrap();
            let page = crossing_retirement.next_page(runtime, execution, limits()).unwrap();
            assert!(page.is_complete());
            assert_eq!(page.entries().map(|entry| entry.commit_id()).collect::<Vec<_>>(),
                [original_basis.observation().commit_id().unwrap()],
                "the exact selector discovers the genuine deletion and no unrelated lifecycle");
            compare(runtime, execution, original_snapshot, target_snapshot, &facts).unwrap();
            assert!(matches!(
                compare(runtime, execution, original_snapshot, before_snapshot, &facts),
                Err(Denial::SourceDiverged)
            ), "a live original entity does not prove retirement");
            assert!(matches!(
                compare(runtime, execution, before_snapshot, target_snapshot, &facts),
                Err(Denial::SourceDiverged)
            ), "target retirement cannot establish a false original fact");
            let Fact::RetiredOutputEntity { kind, created_at, deleted_at, .. } = &fact else { unreachable!() };
            let mut wrong_generation = fact.clone();
            if let Fact::RetiredOutputEntity { entity_id, .. } = &mut wrong_generation {
                *entity_id = EntityId::new(entity.partition_id, entity.local_slot_value(), entity.generation_value() + 1);
            }
            let mut wrong_kind = fact.clone();
            if let Fact::RetiredOutputEntity { kind: actual, .. } = &mut wrong_kind {
                *actual = KindId::new(kind.as_u32() + 1);
            }
            let mut wrong_creation = fact.clone();
            if let Fact::RetiredOutputEntity { created_at: actual, .. } = &mut wrong_creation {
                *actual = VersionId(created_at.as_u64() + 1);
            }
            let mut wrong_deletion = fact.clone();
            if let Fact::RetiredOutputEntity { deleted_at: actual, .. } = &mut wrong_deletion {
                *actual = VersionId(deleted_at.as_u64() + 1);
            }
            for forged in [wrong_generation, wrong_kind, wrong_creation, wrong_deletion] {
                assert!(matches!(compare(runtime, execution, original_snapshot, target_snapshot, &payload(forged)), Err(Denial::SourceDiverged)));
            }
            let cancelled = worth_execution::CancellationSource::new();
            let request = worth_execution::SerialRequest::from_memory(
                worth_execution::SerialMemoryBudget::new(None), cancelled.token(), None,
            );
            cancelled.cancel();
            let stopped = compare(runtime, ExecutionRequest::serial(&request), original_snapshot, target_snapshot, &facts);
            assert!(matches!(stopped, Err(Denial::DependencyComparison(cause))
                if cause.kind() == worth_query_execution::facade::domain_computation::WorthQueryOutputDemandDenialKind::Cancelled),
                "a stopped request remains a typed stop, not source divergence");
        });
    }).unwrap();
}

#[test]
fn paired_aspect_presence_finds_native_optional_upserts_in_authored_history() {
    use worth_foundational::facade::{
        aspects, AbsenceLaw, AspectMaskContract, PortableAspectContractBasis,
        PortableAspectFieldSet, PortableAspectPatchOperation, PortableRecordAspectPatch,
        ScalarAspectType,
    };
    use worth_relational::facade::{
        identity::PartitionId,
        schema::DeclaredAspectContractBinding,
        transactions::{
            ApplyEntityAspectPatchIntent, AspectMutationMode, CreateIntent, EntitySpec,
            FieldAuthoringPatch, UpdateEntityFieldsIntent,
        },
    };
    use worth_testkit_relational::{
        aspect_storage::{
            aspect_key, entity_summary_struct_aspect, field_key,
            publications::{
                begin_main_transaction, changed_entities, release_test_commit_snapshot,
                string_aspect_field_patch,
            },
            AspectSchemaFixture,
        },
        shared_relational_certification_test_execution_policy::serial_request,
    };

    let request = serial_request();
    let execution = ExecutionRequest::serial(&request);
    let aspect = aspect_key("summary");
    let DeclaredAspectContractBinding {
        binding,
        contract: shape_basis,
    } = entity_summary_struct_aspect(aspect.clone(), field_key("summary"));
    let contract = aspects()
        .contract()
        .for_key(aspect.clone())
        .identified_by(shape_basis.identity())
        .at_revision(shape_basis.revision())
        .struct_with(
            aspects()
                .struct_fields()
                .required("title", ScalarAspectType::String)
                .optional("status", ScalarAspectType::String)
                .finish()
                .unwrap(),
            AspectMaskContract::struct_fields(),
            AbsenceLaw::Optional,
            shape_basis.equivalence(),
            shape_basis.evolution(),
        );
    let runtime = AspectSchemaFixture {
        entity_aspects: vec![DeclaredAspectContractBinding {
            binding,
            contract: contract.clone(),
        }],
        ..Default::default()
    }
    .build_runtime();
    let commit = |label: &str, intent| {
        let mut txn = begin_main_transaction(&runtime);
        txn.push_batch(
            WorkerIntentBatch::new(label).push(intent),
            execution.allocation_policy(),
        )
        .unwrap();
        txn.commit(&execution, &runtime).unwrap()
    };
    let basis = || {
        runtime
            .admit_branch_basis(&runtime.main_branch_identity())
            .unwrap()
    };
    let mode = AspectMutationMode::UpsertOptionalOrNoopClear;
    for label in ["field-authoring", "portable-patch"] {
        let birth = commit(
            label,
            MutationIntent::Create(CreateIntent::Entity(EntitySpec {
                partition_id: PartitionId::main(),
                kind_id: KindId(1),
                client_key: label.into(),
                fields: Default::default(),
            })),
        );
        let id = changed_entities(&birth)[0];
        let original = basis();
        let patch = if label == "field-authoring" {
            EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
                entity_id: id,
                fields: FieldAuthoringPatch {
                    field_sets: string_aspect_field_patch([
                        (aspect.clone(), field_key("title"), "initialized"),
                        (
                            aspect.clone(),
                            field_key("status"),
                            "set along with the title",
                        ),
                    ]),
                    mode,
                    ..Default::default()
                },
            })
        } else {
            EntityMutationIntent::ApplyAspectPatch(ApplyEntityAspectPatchIntent {
                entity_id: id,
                aspect_patch: PortableRecordAspectPatch::new([
                    PortableAspectPatchOperation::PatchFields {
                        basis: PortableAspectContractBasis::from_contract(&contract),
                        selected_fields: vec![field_key("title"), field_key("status")],
                        field_sets: vec![PortableAspectFieldSet::new(
                            field_key("title"),
                            worth_foundational::facade::AspectValue::String("initialized".into()),
                        )],
                        field_clears: vec![field_key("status")],
                    },
                ]),
                mode,
            })
        };
        let initialized = commit(label, MutationIntent::Entity(patch));
        let target = basis();
        let original_view = runtime
            .read_truth()
            .project_snapshot(&birth.snapshot)
            .unwrap();
        let target_view = runtime
            .read_truth()
            .project_snapshot(&initialized.snapshot)
            .unwrap();
        let facts = payload(Fact::AspectPresence {
            entity_id: id,
            kind: KindId(1),
            aspect: aspect.clone(),
            present: false,
        });
        compare(
            &runtime,
            execution,
            &birth.snapshot,
            &birth.snapshot,
            &facts,
        )
        .unwrap();
        assert!(matches!(
            compare(
                &runtime,
                execution,
                &birth.snapshot,
                &initialized.snapshot,
                &facts
            ),
            Err(Denial::SourceDiverged)
        ));
        let selection = worth_query_execution::court_doors_for_test::domain_computation::primary_graph::product_operation::correction_source::restored_support::overlap::select(
            execution, &facts, &runtime, &original_view, &target_view,
        ).unwrap();
        let whole = RelationalAuthoredWriteSelector::Record {
            record: RecordRef::Entity(id),
            scope: RelationalAuthoredWriteScope::WholeAspect(aspect.clone()),
        };
        assert!(selection.keys_for_test().iter().any(|key| key == &whole));
        for keys in [&[whole][..], &selection.keys_for_test()[..]] {
            let selected = runtime
                .select_exact_commit(&target.observation(), initialized.commit.commit_id)
                .into_outcome()
                .unwrap();
            let mut cursor = runtime
                .authored_write_history_cursor(execution, &original, selected, keys)
                .unwrap();
            let page = cursor
                .next_page(
                    &runtime,
                    execution,
                    RelationalAuthoredWritePageLimits {
                        maximum_entries: NonZeroUsize::MIN,
                        maximum_source_visits: NonZeroUsize::MIN,
                        maximum_owned_bytes: NonZeroUsize::new(usize::MAX).unwrap(),
                    },
                )
                .unwrap();
            assert!(page.is_complete());
            assert_eq!(
                page.entries()
                    .map(|entry| entry.commit_id())
                    .collect::<Vec<_>>(),
                [initialized.commit.commit_id],
                "{label} must overlap the actual presence read"
            );
        }
        release_test_commit_snapshot(&runtime, &birth);
        release_test_commit_snapshot(&runtime, &initialized);
    }
}
