//! A refused candidate leaves live Native rollback custody.
use super::*;

#[test]
fn native_validation_refusal_and_ancestor_rollback_preserve_the_outer_write() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = ExecutionRequest::serial(&host);
    let runtime = runtime(true);
    let initial = commit(&execution, &runtime, create("existing", &["text"])).unwrap();
    let entity = changed_entities(&initial)[0];
    let mut transaction = begin_main_transaction(&runtime);
    let body = |intent| WorkerIntentBatch::new("savepoint-body").push(intent);
    let attachments = Default::default();

    let swap = patch(
        entity,
        [
            PortableAspectPatchOperation::ClearWhole {
                basis: basis("text"),
            },
            PortableAspectPatchOperation::SetWhole {
                basis: basis("csv"),
                value: ContractValidationInput::Scalar(text("csv")),
            },
        ],
    );
    transaction
        .restage_ordinary_body(
            &execution,
            body(swap),
            &attachments,
            execution.allocation_policy(),
        )
        .unwrap();
    let outer = transaction.create_savepoint().unwrap();
    let inner = transaction.create_savepoint().unwrap();
    transaction
        .restage_ordinary_body(
            &execution,
            body(update(entity, "csv")),
            &attachments,
            execution.allocation_policy(),
        )
        .unwrap();
    let denied = runtime
        .with_validated_staged_read(&execution, &mut transaction, &mut |_| {
            panic!("invalid image must not be disclosed");
        })
        .unwrap_err();
    assert!(matches!(
        denied.invariant_violation_fields(),
        Some(InvariantViolationFields::EntityAspectExclusion {
            active_count: 2,
            ..
        })
    ));
    transaction.rollback_to_savepoint(outer).unwrap();
    let stale = transaction.rollback_to_savepoint(inner).unwrap_err();
    assert_eq!(
        stale.class,
        ConflictClass::InvalidSavepoint {
            savepoint_id: inner
        }
    );

    runtime
        .with_validated_staged_read(&execution, &mut transaction, &mut |pin| {
            assert!(observes_csv(&pin.project_candidate(), &execution, entity));
        })
        .unwrap();
    let committed = transaction.commit(&execution, &runtime).unwrap();
    let view = runtime
        .read_truth()
        .project_snapshot(&committed.snapshot)
        .unwrap();
    assert!(observes_csv(&view, &execution, entity));
}

fn observes_csv(
    view: &worth_relational::facade::read::VisibilityProjectionView,
    execution: &ExecutionRequest<'_, '_>,
    entity: EntityId,
) -> bool {
    let scope = worth_relational::facade::runtime::ProjectionAspectScope::fields(
        aspect_key("csv"),
        [field_key("csv")],
    );
    view.entity_record_with_projection_scope(execution, entity, scope, |record| {
        record
            .observe_aspect_field(&aspect_key("csv"), &field_key("csv"))
            .map(|observed| observed.value() == Some(&text("csv")))
    })
    .unwrap()
    .unwrap_or(false)
}

#[test]
fn rollback_does_not_refresh_a_stale_branch_basis() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = ExecutionRequest::serial(&host);
    let runtime = runtime(true);
    let mut transaction = begin_main_transaction(&runtime);
    let savepoint = transaction.create_savepoint().unwrap();
    transaction
        .push_batch(
            WorkerIntentBatch::new("abandon").push(create("abandoned", &["text"])),
            execution.allocation_policy(),
        )
        .unwrap();
    commit(&execution, &runtime, create("winner", &["text"])).unwrap();
    let winner = head(&runtime);
    transaction.rollback_to_savepoint(savepoint).unwrap();
    transaction
        .push_batch(
            WorkerIntentBatch::new("stale-write").push(create("stale", &["csv"])),
            execution.allocation_policy(),
        )
        .unwrap();
    let failure = runtime
        .with_validated_staged_read(&execution, &mut transaction, &mut |_| {
            panic!("stale read disclosed")
        })
        .unwrap_err();
    assert!(matches!(failure, TransactionCommitError::Conflict { .. }));
    assert_eq!(head(&runtime), winner);
}
