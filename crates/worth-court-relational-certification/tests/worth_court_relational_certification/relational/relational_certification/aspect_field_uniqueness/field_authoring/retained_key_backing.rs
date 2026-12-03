//! A structured birth must fit its actual key backing and respect the request's cap.
use super::*;
use worth_execution::{CancellationSource, SerialMemoryBudget, SerialRequest};

const FIELD_COUNT: usize = 32;

#[test]
fn structured_entity_creation_publishes_all_fields_under_an_ordinary_request() {
    let runtime = structured_world();
    let host = serial_request();
    let execution = ExecutionRequest::serial(&host);

    let result = commit(&execution, &runtime, [structured_birth()]).unwrap();
    let [RecordRef::Entity(entity)] = result.changed_records.as_slice() else {
        panic!("one entity birth");
    };
    let value = summary(&execution, &runtime, *entity).expect("published summary");
    assert_eq!(value.len(), FIELD_COUNT);
    for ordinal in 0..FIELD_COUNT {
        assert_eq!(
            value.get(&field_key(&field_name(ordinal))),
            Some(&AspectValue::String("present".into()))
        );
    }
    runtime
        .snapshots()
        .release_snapshot(&result.snapshot)
        .unwrap();
}

#[test]
fn structured_entity_creation_refuses_a_finite_memory_budget_without_publishing() {
    let runtime = structured_world();
    let branch = runtime.main_branch_identity();
    let (before, _) = runtime.observe_branch(&branch).unwrap();
    let budget = SerialMemoryBudget::new(Some(1024));
    let host = SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    let execution = ExecutionRequest::serial(&host);

    let error = commit(&execution, &runtime, [structured_birth()]).unwrap_err();
    assert!(
        matches!(
            error,
            TransactionCommitError::Execution { denial, .. }
                if matches!(denial.kind, CommitExecutionDenialKind::Cause(
                    RelationalExecutionDenialCause::PolicyMemoryExhausted { requested, admitted, .. }
                ) if requested > admitted)
        ),
        "{error:?}"
    );
    let (after, _) = runtime.observe_branch(&branch).unwrap();
    assert_eq!(after, before);
    assert_eq!(budget.charged_memory_bytes(), 0);
}

fn field_name(ordinal: usize) -> String {
    format!("field-{ordinal:02}")
}

fn structured_world() -> RelationalRuntime {
    let mut shape = aspects()
        .struct_fields()
        .required(field_name(0), ScalarAspectType::String);
    for ordinal in 1..FIELD_COUNT {
        shape = shape.required(field_name(ordinal), ScalarAspectType::String);
    }
    let fixture = AspectSchemaFixture {
        entity_aspects: vec![DeclaredAspectContractBinding {
            binding: AspectBinding::EntityField {
                field: field_key("summary"),
            },
            contract: aspects()
                .contract()
                .for_key(aspect_key("summary"))
                .identified_by(AspectIdentity(910))
                .at_revision(aspects().vocabulary().revision(1))
                .struct_with(
                    shape.finish().unwrap(),
                    AspectMaskContract::struct_fields(),
                    AbsenceLaw::Optional,
                    AspectEquivalenceBasis::ExactCanonicalValue,
                    AspectEvolutionPolicy::Frozen,
                ),
        }],
        ..Default::default()
    };
    RelationalRuntimeApi::builder()
        .schema_registry(fixture.build_registry())
        .build()
        .unwrap()
}

fn structured_birth() -> MutationIntent {
    MutationIntent::Create(CreateIntent::Entity(EntitySpec {
        partition_id: PartitionId::main(),
        kind_id: KindId(1),
        client_key: ClientKey::raw("structured-birth"),
        fields: string_aspect_field_patch((0..FIELD_COUNT).map(|ordinal| {
            (
                aspect_key("summary"),
                field_key(&field_name(ordinal)),
                "present",
            )
        })),
    }))
}
