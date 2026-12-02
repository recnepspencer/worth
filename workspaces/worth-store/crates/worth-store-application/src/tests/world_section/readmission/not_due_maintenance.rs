//! Automatic upkeep proves a commit not due without a worker or journal read,
//! and still enters the worker at the exact count crossing.
use super::*;

/// No worker inspection of several uncovered entries fits one work unit, so
/// every automatic call that enters the worker refuses.
fn limits(entries: u64) -> crate::ApplicationHomeCheckpointLimits {
    crate::ApplicationHomeCheckpointLimits::new(
        std::num::NonZeroU64::new(entries).unwrap(),
        std::num::NonZeroU64::MAX,
    )
    .with_maintenance_allowance(
        std::num::NonZeroU64::MIN,
        std::num::NonZeroU64::new(16 << 20).unwrap(),
    )
}

#[test]
fn not_due_commits_skip_the_worker_until_the_exact_entry_crossing() {
    let directory = tempfile::tempdir().unwrap();
    let policy = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&policy);
    let binding = worth_query_testkit_installation::facade::installation::application_home_binding::admitted_home_binding();
    let build = worth_foundational::facade::ApplicationBuildIdentity::parse(
        "11111111-1111-4111-8111-111111111111",
    )
    .unwrap();
    let opening = crate::ApplicationHomeRequest::new(
        directory.path().to_owned(),
        crate::tests::native_schema::definition(),
        binding,
        build,
    );
    let home = execution
        .in_scope(|_| {
            let recovered = crate::recover_home(opening, &execution).unwrap();
            let admitted = crate::admit_home(recovered, &execution).unwrap();
            crate::readmit_relational(admitted, &execution)
                .unwrap()
                .consume(|home| home)
        })
        .unwrap();
    let (builder, bridge, signal, _attachment) = recipe(&home, &execution);
    let world = super::readmit_attached_world(&home, builder, bridge, &execution).unwrap();
    let checkpoint = signal.checkpoint_port();
    let home =
        super::finish_attachment(home, world, None, Some(signal), checkpoint).consume(|home| home);
    let commit = |label: &str| {
        crate::tests::native_schema::commit(home.relational().runtime(), &execution, label)
    };
    home.checkpoint(&execution).unwrap();
    for label in ["uncovered-1", "uncovered-2", "uncovered-3"] {
        commit(label);
    }
    // Control: with no retained inspection the worker runs and refuses.
    let probe = home.checkpoint_operation(limits(u64::MAX)).unwrap();
    assert!(probe.automatic_checkpoint_maintenance().is_err());
    // A funded explicit inspection is exact and retains its answer.
    let before = home
        .inspect_checkpoint(limits(u64::MAX), &execution)
        .unwrap();
    assert!(!before.due);
    let first = before
        .journals
        .map(|journal| journal.head - journal.covered);
    commit("uncovered-4");
    let grown = home
        .inspect_checkpoint(limits(u64::MAX), &execution)
        .unwrap();
    let per_commit = grown.journals[0].head - before.journals[0].head;
    assert!(
        per_commit > 0,
        "a native commit appends its canonical commit"
    );
    // Due exactly when the canonical journal holds three more commits.
    let crossing = first.into_iter().max().unwrap() + 4 * per_commit;
    let operation = home.checkpoint_operation(limits(crossing)).unwrap();
    for label in ["quiet-1", "quiet-2"] {
        commit(label);
        assert!(
            matches!(operation.automatic_checkpoint_maintenance(), Ok(None)),
            "{label}: a not-due commit never enters the one-unit worker"
        );
    }
    commit("crossing");
    let due = home
        .inspect_checkpoint(limits(crossing), &execution)
        .unwrap();
    assert!(due.due);
    assert_eq!(due.journals[0].head - due.journals[0].covered, crossing);
    assert!(
        operation.automatic_checkpoint_maintenance().is_err(),
        "the exact crossing enters the worker, which this allowance cannot fund"
    );
    let captured = operation.after_advancement(&execution).unwrap().unwrap();
    assert_eq!(captured.covered().0, due.journals[0].head);
    drop((operation, probe));
    drop(home);
}
