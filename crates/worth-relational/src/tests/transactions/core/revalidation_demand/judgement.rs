//! A revalidation demand is what makes a rule judge a record the candidate did
//! not change.

use super::fixtures::*;
use crate::tests::support::*;
use crate::transactions::data::{ConflictClass, RevalidateEntityIntent};
use crate::validation::data::InvariantViolationFields;
use crate::visibility::materialization::read_records::reader::aspect_version_access::entity_aspect_versions;
use worth_foundational::facade::{AspectKey, AspectValue, FieldKey};

#[test]
fn dry_run_preserves_commit_boundary_refusal_and_discards_a_passing_candidate() {
    use worth_execution::{CancellationToken, ExecutionRequest, LeaseRequest};
    use worth_foundational::{
        DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
    };

    let lease = crate::tests::support::test_execution_authority()
        .request_lease(LeaseRequest {
            policy: ExecutionRequestPolicy::new(
                ExecutionPosture::Serial,
                DeterminismContract::CanonicalBitwise,
                ExecutionBudget::new(std::num::NonZeroUsize::MIN, Some(32 << 20), Some(1 << 20)),
            ),
            deadline: None,
            cancellation: CancellationToken::new(),
        })
        .unwrap();
    let execution = ExecutionRequest::leased(&lease);
    let runtime = strictness_runtime();
    let offending = create_entity(&execution, &runtime, "oversized");
    let compliant = create_entity(&execution, &runtime, COMPLIANT_NAME);
    let mode = create_entity(&execution, &runtime, "lax");
    let version = runtime.current_version_id();
    let count = runtime.history().immutable_commit_count();
    let staged = |name, entity| {
        let mut transaction = test_owner_begin_transaction_for_main(&runtime);
        transaction
            .push_batch(
                strict_mode_batch(name, mode).push(revalidate(entity)),
                execution.allocation_policy(),
            )
            .unwrap();
        transaction
    };

    let error = staged("refused-dry-run", offending)
        .dry_run(&lease, &runtime)
        .unwrap_err();
    assert_rejected_by_strictness_rule(&error);
    assert_eq!(runtime.current_version_id(), version);
    let discarded = staged("passing-dry-run", compliant)
        .dry_run(&lease, &runtime)
        .unwrap();
    assert_eq!(discarded.branch(), &BranchId("main".to_owned()));
    assert_eq!(runtime.current_version_id(), version);
    assert_eq!(runtime.history().immutable_commit_count(), count);
    assert_eq!(
        committed_name(&execution, &runtime, mode).as_deref(),
        Some("lax")
    );

    let committed = staged("actual-commit", compliant)
        .commit(&execution, &runtime)
        .unwrap();
    assert_eq!(
        committed_name(&execution, &runtime, mode).as_deref(),
        Some("strict")
    );
    release_test_commit_snapshot(&runtime, &committed);
}

#[test]
fn a_revalidation_demand_makes_a_rule_judge_and_reject_an_unchanged_record() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = strictness_runtime();
    let offending = create_entity(execution, &runtime, "oversized");
    let mode = create_entity(execution, &runtime, "lax");

    let mut transaction = test_owner_begin_transaction_for_main(&runtime);
    transaction
        .push_batch(
            strict_mode_batch("adopt-strict", mode).push(revalidate(offending)),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("staging stays within configured resource budgets");
    let error = transaction
        .commit(execution, &runtime)
        .expect_err("the strict reading rejects the unchanged record");

    assert_rejected_by_strictness_rule(&error);
}

#[test]
fn without_the_demand_the_same_candidate_leaves_the_record_unjudged() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = strictness_runtime();
    let offending = create_entity(execution, &runtime, "oversized");
    let mode = create_entity(execution, &runtime, "lax");

    let mut transaction = test_owner_begin_transaction_for_main(&runtime);
    transaction
        .push_batch(
            strict_mode_batch("adopt-strict-only", mode),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("staging stays within configured resource budgets");
    let outcome = transaction
        .commit(execution, &runtime)
        .expect("the offending record is never touched, so no rule judges it");

    release_test_commit_snapshot(&runtime, &outcome);
    assert_eq!(
        committed_name(execution, &runtime, offending),
        Some("oversized".to_owned()),
        "the unjudged record is also unchanged"
    );
}

#[test]
fn a_passing_demand_leaves_the_record_and_its_aspect_versions_untouched() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = strictness_runtime();
    let compliant = create_entity(execution, &runtime, COMPLIANT_NAME);
    let before_state = committed_name(execution, &runtime, compliant);
    let before_versions = entity_aspect_versions(
        &runtime.partitions,
        &runtime.services.symbols,
        execution,
        compliant,
    )
    .expect("aspect-version request remains live")
    .expect("aspect versions before the demand");

    let mut transaction = test_owner_begin_transaction_for_main(&runtime);
    transaction
        .push_batch(
            revalidation_batch("revalidate-compliant", [compliant]),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("staging stays within configured resource budgets");
    let outcome = transaction
        .commit(execution, &runtime)
        .expect("the compliant record passes the strict reading");

    assert!(
        changed_entities(&outcome).is_empty(),
        "a demand authors nothing, so it changes no record: {:?}",
        outcome.changed_records
    );
    assert!(
        outcome.patch().is_empty(),
        "a demand authors nothing, so there is no patch to deliver"
    );
    release_test_commit_snapshot(&runtime, &outcome);
    assert_eq!(committed_name(execution, &runtime, compliant), before_state);
    assert_eq!(
        entity_aspect_versions(
            &runtime.partitions,
            &runtime.services.symbols,
            execution,
            compliant
        )
        .expect("aspect-version request remains live")
        .expect("aspect versions after the demand"),
        before_versions,
        "no aspect version may move for a record nothing was written to"
    );
}

#[test]
fn a_demand_for_a_record_this_branch_does_not_have_is_refused_as_a_stale_target() {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host_request);

    let runtime = strictness_runtime();
    let present = create_entity(execution, &runtime, COMPLIANT_NAME);
    let absent = crate::facade::identity::EntityId::new(
        present.partition_id,
        present.local_slot_value() + 4_096,
        present.generation_value(),
    );

    let mut transaction = test_owner_begin_transaction_for_main(&runtime);
    transaction
        .push_batch(
            revalidation_batch("revalidate-absent", [absent]),
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("staging stays within configured resource budgets");
    let error = transaction
        .commit(execution, &runtime)
        .expect_err("a demand names an existing record or it names nothing");

    let TransactionCommitError::Conflict { error, .. } = &error else {
        panic!("expected a commit conflict, got {error:?}");
    };
    assert!(
        matches!(
            &error.class,
            ConflictClass::StaleTarget {
                target: crate::transactions::data::ExistingRecordTarget::Entity(entity_id),
                ..
            } if *entity_id == absent
        ),
        "expected a stale target naming the absent record, got {:?}",
        error.class
    );
}

fn revalidate(entity_id: crate::facade::identity::EntityId) -> MutationIntent {
    MutationIntent::Entity(EntityMutationIntent::Revalidate(RevalidateEntityIntent {
        entity_id,
    }))
}

fn strict_mode_batch(label: &str, mode: crate::facade::identity::EntityId) -> WorkerIntentBatch {
    WorkerIntentBatch::new(label).push(MutationIntent::Entity(EntityMutationIntent::UpdateFields(
        UpdateEntityFieldsIntent {
            entity_id: mode,
            fields: crate::transactions::data::AspectFieldPatch::from_locator(
                crate::transactions::data::planned_single_field_locator(
                    AspectKey::new("name").expect("valid test aspect key"),
                    FieldKey::new("name").expect("valid test field key"),
                ),
                AspectValue::String(STRICT_MODE_NAME.into()),
            )
            .into(),
        },
    )))
}

fn assert_rejected_by_strictness_rule(error: &TransactionCommitError) {
    let TransactionCommitError::Conflict { error, .. } = error else {
        panic!("expected a commit conflict, got {error:?}");
    };
    assert!(
        matches!(
            &error.class,
            ConflictClass::InvariantViolation {
                fields: InvariantViolationFields::CustomInvariantViolation { identity, .. },
                ..
            } if identity.rule_id.as_str() == STRICTNESS_RULE_ID
        ),
        "expected the strictness rule to be named as the rejecting rule, got {:?}",
        error.class
    );
}

fn committed_name(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    entity_id: crate::facade::identity::EntityId,
) -> Option<String> {
    let current = runtime
        .read_truth()
        .read_version(execution, runtime.current_version_id())
        .expect("read request remains live");
    read_entity_name(current.get_entity(entity_id).expect("record is present"))
}
