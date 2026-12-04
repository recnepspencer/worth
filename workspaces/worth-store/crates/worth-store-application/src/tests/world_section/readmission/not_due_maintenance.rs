//! Automatic upkeep proves a commit not due without a worker or journal read,
//! and still enters the worker at the exact count or payload-byte crossing.
use super::*;

/// No worker inspection of several uncovered entries fits one work unit, so
/// every automatic call that enters the worker refuses.
fn limits(entries: u64, payload_bytes: u64) -> crate::ApplicationHomeCheckpointLimits {
    crate::ApplicationHomeCheckpointLimits::new(
        std::num::NonZeroU64::new(entries).unwrap(),
        std::num::NonZeroU64::new(payload_bytes).unwrap(),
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
    let home = open_attached_home(&directory, &execution);
    let commit = |label: &str| {
        crate::tests::native_schema::commit(home.relational().runtime(), &execution, label)
    };
    home.checkpoint(&execution).unwrap();
    for label in ["uncovered-1", "uncovered-2", "uncovered-3"] {
        commit(label);
    }
    // Control: with no retained inspection the worker runs and refuses.
    let probe = home
        .checkpoint_operation(limits(u64::MAX, u64::MAX))
        .unwrap();
    assert!(probe.automatic_checkpoint_maintenance(&execution).is_err());
    // A funded explicit inspection is exact and retains its answer.
    let before = home
        .inspect_checkpoint(limits(u64::MAX, u64::MAX), &execution)
        .unwrap();
    assert!(!before.due);
    let first = before
        .journals
        .map(|journal| journal.head - journal.covered);
    commit("uncovered-4");
    let grown = home
        .inspect_checkpoint(limits(u64::MAX, u64::MAX), &execution)
        .unwrap();
    let per_commit = grown.journals[0].head - before.journals[0].head;
    assert!(
        per_commit > 0,
        "a native commit appends its canonical commit"
    );
    // Due exactly when the canonical journal holds three more commits.
    let crossing = first.into_iter().max().unwrap() + 4 * per_commit;
    let operation = home
        .checkpoint_operation(limits(crossing, u64::MAX))
        .unwrap();
    for label in ["quiet-1", "quiet-2"] {
        commit(label);
        assert!(
            matches!(
                operation.automatic_checkpoint_maintenance(&execution),
                Ok(None)
            ),
            "{label}: a not-due commit never enters the one-unit worker"
        );
    }
    commit("crossing");
    let due = home
        .inspect_checkpoint(limits(crossing, u64::MAX), &execution)
        .unwrap();
    assert!(due.due);
    assert_eq!(due.journals[0].head - due.journals[0].covered, crossing);
    assert!(
        operation
            .automatic_checkpoint_maintenance(&execution)
            .is_err(),
        "the exact crossing enters the worker, which this allowance cannot fund"
    );
    let captured = operation.after_advancement(&execution).unwrap().unwrap();
    assert_eq!(captured.covered().0, due.journals[0].head);
    drop((operation, probe));
    drop(home);
}

#[test]
fn not_due_commits_skip_the_worker_until_the_exact_payload_bytes_crossing() {
    let directory = tempfile::tempdir().unwrap();
    let policy = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&policy);
    let home = open_attached_home(&directory, &execution);
    let commit = |label: &str| {
        crate::tests::native_schema::commit(home.relational().runtime(), &execution, label)
    };
    home.checkpoint(&execution).unwrap();
    for label in ["payload-1", "payload-2", "payload-3"] {
        commit(label);
    }
    let before = home
        .inspect_checkpoint(limits(u64::MAX, u64::MAX), &execution)
        .unwrap();
    assert!(!before.due);
    let before_bytes: u64 = before
        .journals
        .iter()
        .map(|journal| journal.uncovered_payload_bytes.unwrap())
        .sum();
    commit("payload-4");
    let after_one = home
        .inspect_checkpoint(limits(u64::MAX, u64::MAX), &execution)
        .unwrap();
    let after_one_bytes: u64 = after_one
        .journals
        .iter()
        .map(|journal| journal.uncovered_payload_bytes.unwrap())
        .sum();
    let per_commit_bytes = after_one_bytes - before_bytes;
    assert!(per_commit_bytes > 0);
    // Due once two more commits accumulate onto `after_one_bytes`.
    let crossing = after_one_bytes + 2 * per_commit_bytes;
    let operation = home
        .checkpoint_operation(limits(u64::MAX, crossing))
        .unwrap();
    commit("payload-5");
    assert!(
        matches!(
            operation.automatic_checkpoint_maintenance(&execution),
            Ok(None)
        ),
        "strictly below payload_bytes limit skips the one-unit worker"
    );
    // A slightly longer label guarantees crossing `>= crossing` on this commit.
    commit("payload-6-crossing");
    let due = home
        .inspect_checkpoint(limits(u64::MAX, crossing), &execution)
        .unwrap();
    assert!(due.due);
    assert!(
        operation
            .automatic_checkpoint_maintenance(&execution)
            .is_err(),
        "crossing payload_bytes enters the worker, which this allowance cannot fund"
    );
    let captured = operation.after_advancement(&execution).unwrap().unwrap();
    assert_eq!(captured.covered().0, due.journals[0].head);
    drop(operation);
    drop(home);
}

/// Pool frame accesses: every journal entry an inspection walks reads its
/// header through the residency pool.
fn frame_accesses(home: &WorldReadmittedApplicationHome<(), (), (), (), ()>) -> u64 {
    let counters = home.home.context.serving.residency_observation().counters();
    counters.hits() + counters.faults() + counters.coalesced_waiters()
}

/// A backlog wake reaches advancement past the commit-side memo check; the
/// retained inspection answers there too, reading no journal entry, and
/// never hides a due checkpoint (`CadenceMemoUpkeep.lean`, `vector_*`).
#[test]
fn a_retained_not_due_inspection_answers_advancement_without_journal_reads() {
    let directory = tempfile::tempdir().unwrap();
    let policy = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(16 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = ExecutionRequest::serial(&policy);
    let home = open_attached_home(&directory, &execution);
    let commit = |label: &str| {
        crate::tests::native_schema::commit(home.relational().runtime(), &execution, label)
    };
    home.checkpoint(&execution).unwrap();
    for label in ["walk-1", "walk-2", "walk-3", "walk-4"] {
        commit(label);
    }
    // Control: an explicit inspection walks every uncovered entry.
    let before = frame_accesses(&home);
    let walked = home
        .inspect_checkpoint(limits(u64::MAX, u64::MAX), &execution)
        .unwrap();
    let uncovered = walked.journals[0].head - walked.journals[0].covered;
    assert!(uncovered >= 4 && !walked.due);
    assert!(frame_accesses(&home) - before >= uncovered);
    let operation = home
        .checkpoint_operation(limits(u64::MAX, u64::MAX))
        .unwrap();
    commit("walk-5");
    let before = frame_accesses(&home);
    assert!(matches!(operation.after_advancement(&execution), Ok(None)));
    assert_eq!(
        frame_accesses(&home),
        before,
        "the retained inspection answers without reading a journal entry"
    );
    // The same retained memo under a one-entry trigger proves nothing: the
    // due checkpoint runs.
    let due = home
        .checkpoint_operation(limits(1, u64::MAX))
        .unwrap()
        .after_advancement(&execution)
        .unwrap();
    assert!(
        due.is_some(),
        "a retained memo never hides a due checkpoint"
    );
    drop(operation);
    drop(home);
}
