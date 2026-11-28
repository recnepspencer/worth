//! Adoption evaluates the complete optional struct before choosing a receipt path.
use super::*;
use worth_foundational::facade::{
    aspects, AbsenceLaw, AspectBinding, AspectEquivalenceBasis, AspectEvolutionPolicy,
    AspectIdentity, AspectMaskContract, ContractValidatedAspectValueView, ScalarAspectType,
};
use worth_relational::facade::{
    mvcc::{RelationalPublicationAdoptionRequest, RelationalPublicationAppendix},
    runtime::RelationalRuntimeApi,
    schema::{
        register_current_publication_storage, DeclaredAspectContractBinding,
        RelationalSchemaRegistry,
    },
    transactions::{
        planned_single_field_locator, AspectMutationMode, CreateIntent, EntityMutationIntent,
        EntitySpec, FieldAuthoringPatch, MutationIntent, UpdateEntityFieldsIntent,
    },
};
use worth_testkit_relational::{
    aspect_storage::{
        aspect_key, field_key,
        publications::{release_test_commit_snapshot, string_aspect_field_patch},
        AspectSchemaFixture,
    },
    shared_relational_certification_test_execution_policy::serial_request,
};

#[test]
fn adoption_judges_disjoint_optional_upsert_fragments_together() {
    let request = serial_request();
    let execution = &ExecutionRequest::serial(&request);
    let aspect = aspect_key("summary");
    let contract = aspects()
        .contract()
        .for_key(aspect.clone())
        .identified_by(AspectIdentity(991))
        .at_revision(aspects().vocabulary().revision(1))
        .struct_with(
            aspects()
                .struct_fields()
                .required("title", ScalarAspectType::String)
                .required("owner", ScalarAspectType::String)
                .optional("label", ScalarAspectType::String)
                .optional("status", ScalarAspectType::String)
                .finish()
                .unwrap(),
            AspectMaskContract::struct_fields(),
            AbsenceLaw::Optional,
            AspectEquivalenceBasis::ExactCanonicalValue,
            AspectEvolutionPolicy::Frozen,
        );
    let fixture = AspectSchemaFixture {
        entity_aspects: vec![DeclaredAspectContractBinding {
            binding: AspectBinding::EntityField {
                field: field_key("summary"),
            },
            contract,
        }],
        ..Default::default()
    };
    let registry = register_current_publication_storage(
        fixture.build_registry(),
        &fixture.schema_id,
        fixture.schema_version_id,
    )
    .unwrap();
    let mut runtime = RelationalRuntimeApi::builder()
        .schema_registry(registry)
        .build()
        .unwrap();
    let (owner, installed) = runtime
        .prepare_initial_schema_installation()
        .unwrap()
        .install(RelationalSchemaRegistry::new())
        .unwrap()
        .issue_application_publication_owner();
    let installed =
        installed.with_source_scope_owned_producers([("native-creator".into(), KindId(1))]);
    let entity = |key: &str| EntitySpec {
        partition_id: PartitionId::main(),
        kind_id: KindId(1),
        client_key: key.into(),
        fields: Default::default(),
    };
    let mut transaction = begin_main_transaction(&runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new("source").push(MutationIntent::Create(CreateIntent::Entity(
                entity("source"),
            ))),
            execution.allocation_policy(),
        )
        .unwrap();
    let source = transaction.commit(execution, &runtime).unwrap();
    let mut meaning = native_meaning_fixture("native-creator");
    meaning.source_scope = source
        .created_entity(&CreatedEntityRef {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: "source".into(),
        })
        .unwrap();
    let output = CreatedEntityRef {
        partition_id: PartitionId::main(),
        kind_id: KindId(1),
        client_key: "output".into(),
    };
    let birth = publish(
        &runtime,
        execution,
        &installed,
        WorkerIntentBatch::new("birth").push(MutationIntent::Create(CreateIntent::Entity(entity(
            "output",
        )))),
        RequiredOutputPublication::Birth {
            admission: owner.admit_required_output("native-creator", [1; 32]),
            absence: None,
            meaning,
            roles: vec![RequiredOutputRoleTarget {
                role: "output-0".into(),
                entity_name: "native-unit-output".into(),
                kind: KindId(1),
                posture: RequiredOutputRolePosture::Create,
                target: EntityReference::Created(output.clone()),
            }],
        },
    )
    .unwrap();
    let id = birth.created_entity(&output).unwrap();
    let previous = birth.required_output_publication(&installed).unwrap();
    let basis = runtime
        .admit_branch_basis(&runtime.main_branch_identity())
        .unwrap();
    let roles = [RequiredOutputRoleTarget {
        role: "output-0".into(),
        entity_name: "native-unit-output".into(),
        kind: KindId(1),
        posture: RequiredOutputRolePosture::Preserve,
        target: EntityReference::Existing(id),
    }];
    let judge = |batch| {
        runtime.prepare_publication_appendix(
            execution,
            &basis,
            batch,
            &Default::default(),
            RelationalPublicationAppendix::fresh_entity(entity("receipt"), 1),
            Some(RelationalPublicationAdoptionRequest {
                producer: "native-creator",
                installed: &installed,
                previous: &previous,
                implementation: &previous.meaning().implementation,
                roles: &roles,
            }),
        )
    };
    let patch = |fields| {
        MutationIntent::Entity(EntityMutationIntent::UpdateFields(
            UpdateEntityFieldsIntent {
                entity_id: id,
                fields,
            },
        ))
    };
    let noop =
        ["label", "status"]
            .into_iter()
            .fold(WorkerIntentBatch::new("noop"), |batch, field| {
                batch.push(patch(FieldAuthoringPatch {
                    field_clears: vec![planned_single_field_locator(
                        aspect.clone(),
                        field_key(field),
                    )],
                    mode: AspectMutationMode::UpsertOptionalOrNoopClear,
                    ..Default::default()
                }))
            });
    assert!(judge(noop).unwrap().omitted_appendix());

    let changing = [("title", "review"), ("owner", "author")].into_iter().fold(
        WorkerIntentBatch::new("initialize"),
        |batch, (field, value)| {
            batch.push(patch(FieldAuthoringPatch {
                field_sets: string_aspect_field_patch([(aspect.clone(), field_key(field), value)]),
                mode: AspectMutationMode::UpsertOptionalOrNoopClear,
                ..Default::default()
            }))
        },
    );
    let selection = judge(changing).expect("the fragments together supply every required field");
    assert!(!selection.omitted_appendix());
    let mut transaction = begin_main_transaction(&runtime);
    transaction
        .push_publication_body(selection, execution.allocation_policy())
        .unwrap();
    let committed = transaction.commit(execution, &runtime).unwrap();
    assert!(committed
        .created_entity(&CreatedEntityRef {
            client_key: "receipt".into(),
            ..output
        })
        .is_some());
    let view = runtime
        .read_truth()
        .project_snapshot(&committed.snapshot)
        .unwrap();
    view.read_exact_entity_state(execution, id, |_, state| {
        let ContractValidatedAspectValueView::Struct(value) =
            state.unwrap().get(&aspect).unwrap().view()
        else {
            panic!("published summary must contain a struct");
        };
        for (field, expected) in [("title", "review"), ("owner", "author")] {
            assert_eq!(
                value.get(&field_key(field)),
                Some(&worth_foundational::facade::AspectValue::String(
                    expected.into()
                ))
            );
        }
    })
    .unwrap()
    .unwrap();
    for commit in [&source, &birth, &committed] {
        release_test_commit_snapshot(&runtime, commit);
    }
}
