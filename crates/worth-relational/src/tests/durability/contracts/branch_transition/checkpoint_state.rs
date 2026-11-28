use super::*;
use crate::facade::durability::{RecoveryFailureClass, RecoveryVerificationMode};
use crate::facade::mvcc::RelationalTransactionIntent;
use worth_relational_durability::internal_port::durability::data::checkpoint_images::DurableCheckpointFieldsFixturePort as _;

#[test]
fn a_deleting_checkpoint_cell_requires_its_retired_name() {
    let request = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&request);
    let medium = OwnedTestDurableMedium::new();
    let runtime = durable_runtime_for_medium(&medium);
    create_entity(execution, &runtime, "source");
    fork(execution, &runtime, "pending");
    let identity = runtime
        .branch_identity(&BranchId("pending".into()))
        .unwrap();
    let (_, basis) = runtime.observe_branch(&identity).unwrap();
    let transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    runtime
        .owner_component_services()
        .lifecycle_port()
        .delete_branch(execution, &identity)
        .unwrap();
    drop(transaction);
    drop(basis);
    capture_and_file_checkpoint(execution, &runtime, &medium);
    let mut recovered = durable_runtime_for_medium(&OwnedTestDurableMedium::new());
    let mut plan = medium
        .recovery_plan(
            execution,
            &recovered,
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .unwrap();
    plan.checkpoint
        .as_mut()
        .unwrap()
        .retired_branch_names_mut_for_test()
        .clear();
    let error = expect_durability_failure(
        recovered
            .durability_recovery()
            .recover(execution, plan)
            .unwrap_err(),
    );
    assert_eq!(error.class, RecoveryFailureClass::CorruptCheckpoint);
    assert!(
        error
            .detail
            .contains("deleting branch `pending` has no retired name"),
        "{error:?}"
    );
    assert_eq!(recovered.history().immutable_commit_count(), 0);
}

#[test]
fn m6_branch_resurrection_mutant_killed() {
    use crate::branch::lifecycle::delete::set_m6_skip_branch_name_retirement_for_test;
    use crate::facade::branch::{RelationalBranchTransitionStop, RelationalForkDenial};
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            set_m6_skip_branch_name_retirement_for_test(false);
        }
    }
    let _reset = Reset;
    let request = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let run_witness = |skip_retirement: bool| -> Result<(), RelationalForkDenial> {
        let medium = OwnedTestDurableMedium::new();
        let runtime = durable_runtime_for_medium(&medium);
        create_entity(execution, &runtime, "m6-seed");
        fork(execution, &runtime, "m6-doomed");
        let doomed_id = runtime
            .branch_identity(&BranchId("m6-doomed".into()))
            .unwrap();
        set_m6_skip_branch_name_retirement_for_test(skip_retirement);
        runtime
            .owner_component_services()
            .lifecycle_port()
            .delete_branch(execution, &doomed_id)
            .unwrap();
        set_m6_skip_branch_name_retirement_for_test(false);
        let (_, src) = runtime.observe_fork_source(&main).unwrap();
        match runtime.owner_component_services().fork_port().fork_branch(
            execution,
            BranchId("m6-doomed".into()),
            src,
        ) {
            Ok(_) => Ok(()),
            Err(RelationalBranchTransitionStop::Denied(denial)) => Err(denial),
            Err(other) => panic!("unexpected fork stop: {other:?}"),
        }
    };
    assert_eq!(run_witness(false), Err(RelationalForkDenial::RetiredTarget));
    assert_eq!(
        run_witness(true),
        Ok(()),
        "M6 mutant skipping name retirement must resurrect retired branch name"
    );
}
