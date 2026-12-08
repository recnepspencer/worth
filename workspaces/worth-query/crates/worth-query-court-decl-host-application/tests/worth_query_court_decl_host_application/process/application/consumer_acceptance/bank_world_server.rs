//! Bank World (regulated multi-principal server): account and ledger tables larger
//! than resident memory, concurrent independent branch preparation without a
//! whole-Store preparation lock, a resumable audit cursor across consolidation and
//! index discard, typed retryable memory saturation, and Store maintenance that
//! retires displaced segment generations after branch retirement while every
//! account stays readable.
use super::{
    checkpoint, commit, create_record, fork, open_budgeted, read_entity as read_account,
    retire_and_checkpoint,
};
use crate::process::application::historical_cursors::drain_cursor;
use std::sync::{Arc, Barrier};
use worth_execution::report::{DenialClass, Disposition, Reportable, RetryHint};
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::mvcc::{RelationalPublicationOutcome, RelationalTransactionIntent};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::schema::{SchemaId, SchemaVersionId};
use worth_relational::facade::storage::RelationalStorageUnavailableCause;
use worth_relational::facade::transactions::RelationalExecutionDenialCause;
use worth_runtime_world::facade::{
    CanonicalKeyDomain, HistoricalBasisRetentionKind, HistoricalQueryContract,
    HistoricalReadDenial, ORDERING_CANONICAL_ASC, PROJECTION_CANONICAL_FULL,
};
use worth_store_application::HistoricalChunkGeometry;

const LEDGER_PARTITIONS: u32 = 12;
const ACCOUNTS_PER_PARTITION: usize = 1;

fn server_budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 24 * 1024,
        historical_working_set_bytes: 24 * 1024,
        max_in_flight_fill_bytes: 64 * 1024,
        streaming_window_bytes: 4 * 1024,
    }
}

/// The ledger is authored by a batch importer with ample memory.
fn importer_budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 1024 * 1024,
        historical_working_set_bytes: 256 * 1024,
        max_in_flight_fill_bytes: 256 * 1024,
        streaming_window_bytes: 16 * 1024,
    }
}

/// Accounts across ledger partitions, each partition larger than a fair share of memory.
fn open_ledger(runtime: &RelationalRuntime, execution: &ExecutionRequest<'_, '_>) -> Vec<EntityId> {
    let main = BranchId("main".into());
    let mut accounts = Vec::new();
    for partition in 1..=LEDGER_PARTITIONS {
        let mut batch = worth_relational::facade::transactions::WorkerIntentBatch::new(format!(
            "bank-ledger-{partition}"
        ));
        for slot in 0..ACCOUNTS_PER_PARTITION {
            let step = partition as usize * 100 + slot;
            batch
                .intents
                .extend(create_record(step, partition, 3072).intents);
        }
        accounts.extend(commit(runtime, execution, &main, batch).entities());
    }
    accounts
}

#[test]
fn bank_world_ledger_beyond_memory_saturates_with_typed_memory_exhausted_and_prepares_branches_concurrently(
) {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("bank");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let (teller_a, teller_b) = (BranchId("teller-a".into()), BranchId("teller-b".into()));
    let (accounts, expected) = {
        let home = open_budgeted(&location, importer_budget(), true, &execution);
        let runtime = home.home.relational().runtime();
        let accounts = open_ledger(runtime, &execution);
        let expected: Vec<_> = accounts
            .iter()
            .map(|a| read_account(runtime, &execution, &main, *a))
            .collect();
        home.home.checkpoint(&execution).unwrap();
        crate::durable_run::world::close(home, &execution);
        (accounts, expected)
    };

    let home = open_budgeted(&location, server_budget(), false, &execution);
    let runtime = home.home.relational().runtime();
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    // One whole-ledger observation borrows every partition at once: genuine saturation.
    let denial = runtime
        .read_truth()
        .read_observation(&execution, &basis.observation())
        .expect_err("whole-ledger read must saturate the server budget");
    assert!(
        matches!(&denial, RelationalExecutionDenialCause::StorageUnavailable(unavailable)
            if unavailable.cause == RelationalStorageUnavailableCause::MemoryExhausted),
        "saturation is the typed transient MemoryExhausted cause, got {denial:?}"
    );
    assert_eq!(
        (denial.denial_class(), denial.disposition()),
        (
            DenialClass::Exhausted,
            Disposition::Retry(RetryHint::AfterBackoff)
        ),
        "Relational saturation reports the same retryable disposition as a historical read"
    );
    drop(basis);
    let pressure = runtime
        .inspect_what_happened()
        .residency_pressure()
        .unwrap();
    assert_eq!(
        pressure.head_borrowed_bytes, 0,
        "refusal releases every borrow: {pressure:?}"
    );
    // Retrying account by account succeeds and every balance is exactly what was written.
    for (account, value) in accounts.iter().zip(&expected) {
        assert_eq!(&read_account(runtime, &execution, &main, *account), value);
    }

    crate::durable_run::world::close(home, &execution);

    // Two tellers prepare at the same time on independent branches. Both
    // candidates exist before either publishes, and both then publish.
    let home = open_budgeted(&location, importer_budget(), false, &execution);
    let runtime = home.home.relational().runtime();
    fork(runtime, &execution, &main, &teller_a);
    fork(runtime, &execution, &main, &teller_b);
    let rendezvous = Arc::new(Barrier::new(2));
    let (prepared_a, prepared_b) = std::thread::scope(|scope| {
        let prepare = |branch: &BranchId, step: usize| {
            let barrier = Arc::clone(&rendezvous);
            let branch = branch.clone();
            scope.spawn(move || {
                let request = crate::workload::serial_request();
                let execution = ExecutionRequest::serial(&request);
                let identity = runtime.branch_identity(&branch).unwrap();
                let (_, basis) = runtime.observe_branch(&identity).unwrap();
                let mut transaction = runtime
                    .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                    .unwrap();
                transaction
                    .push_batch(create_record(step, 3, 64), execution.allocation_policy())
                    .unwrap();
                barrier.wait();
                runtime
                    .prepare_branch_transaction(&execution, transaction)
                    .unwrap()
            })
        };
        let a = prepare(&teller_a, 9_001);
        let b = prepare(&teller_b, 9_002);
        (a.join().unwrap(), b.join().unwrap())
    });
    for prepared in [prepared_a, prepared_b] {
        let RelationalPublicationOutcome::Performed(performed) = runtime
            .publication_port()
            .compare_and_publish(&execution, prepared)
        else {
            panic!("independent teller preparation must publish onto the Home frontier");
        };
        let settled = runtime.settle_performed_publication(performed).unwrap();
        runtime
            .snapshots()
            .release_snapshot(&settled.snapshot)
            .unwrap();
    }
    // Each teller keeps posting ledger entries on its own branch; an ordinary
    // checkpoint seals them, then both retire. Sealed, the postings fill
    // several 16 KiB pages, so the retirement returns the tellers' own segment
    // files, not merely garbage maintenance had not yet compacted.
    for (offset, teller) in [&teller_a, &teller_b].into_iter().enumerate() {
        for posting in 0..12 {
            commit(
                runtime,
                &execution,
                teller,
                create_record(9_100 + offset * 100 + posting, 3, 2048),
            );
        }
    }

    checkpoint(&home, &execution);
    let space = retire_and_checkpoint(&home, &location, &[teller_a, teller_b], &execution);
    eprintln!("Bank World segment bytes across teller retirement: {space:?}");
    space.assert_segments_returned("Bank World teller retirement");
    for (account, value) in accounts.iter().zip(&expected) {
        assert_eq!(&read_account(runtime, &execution, &main, *account), value);
    }
    crate::durable_run::world::close(home, &execution);
}

fn ledger_query(
    schema: &worth_runtime_world::facade::SchemaVersionIdentity,
) -> HistoricalQueryContract {
    HistoricalQueryContract::new(
        schema.clone(),
        CanonicalKeyDomain::Entity,
        Some(KindId(1)),
        PROJECTION_CANONICAL_FULL,
        ORDERING_CANONICAL_ASC,
    )
}

#[test]
fn bank_world_audit_cursor_resumes_after_consolidation_index_discard_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("bank-audit");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let audit_budget = ResidencyBudget {
        historical_working_set_bytes: 64 * 1024,
        streaming_window_bytes: 16 * 1024,
        ..server_budget()
    };
    let geometry = HistoricalChunkGeometry {
        rows_per_chunk: 4,
        inline_history_limit: 1,
        continuation_page_versions: 2,
        layered_initial: true,
    };
    let (receipt, wire_token, first_page, audited) = {
        let home = open_budgeted(&location, importer_budget(), true, &execution);
        let runtime = home.home.relational().runtime();
        let accounts = open_ledger(runtime, &execution);
        for (posting, account) in accounts.iter().enumerate().take(8) {
            commit(
                runtime,
                &execution,
                &main,
                crate::batches::update(*account, 300 + posting),
            );
        }
        let store = home.home.historical_basis_store(audit_budget).unwrap();
        let receipt = store
            .retain_relational_branch_revision(
                runtime,
                &execution,
                &main,
                SchemaId("bank.ledger.audit".into()),
                SchemaVersionId(1),
                &[KindId(1)],
                &[],
                HistoricalBasisRetentionKind::PinLease,
                geometry,
            )
            .expect("retain audited ledger revision");
        let query = ledger_query(&receipt.schema_version);
        let open = || {
            store
                .open_historical_cursor(
                    &execution,
                    receipt.commit_id,
                    receipt.root_semantic_commitment,
                    query.clone(),
                    &receipt.schema_version,
                )
                .unwrap()
        };
        let audited = drain_cursor(&mut open(), &execution, 5);
        assert_eq!(audited.len(), accounts.len());
        let mut cursor = open();
        let page = cursor.next_page(&execution, 5).unwrap();
        let wire_token = page.checkpoint_token().encode_wire();
        let first_page = page.into_rows();
        drop(cursor);
        for (posting, account) in accounts.iter().enumerate() {
            commit(
                runtime,
                &execution,
                &main,
                crate::batches::update(*account, 800 + posting),
            );
        }
        home.home.checkpoint(&execution).unwrap();
        store.consolidate_basis(receipt.commit_id).unwrap();
        assert!(
            store.discard_auxiliary_indexes() > 0,
            "audit indexes existed to discard"
        );
        drop(store);
        crate::durable_run::world::close(home, &execution);
        (receipt, wire_token, first_page, audited)
    };

    let query = ledger_query(&receipt.schema_version);
    // A server process whose streaming window cannot hold one ledger row gets the
    // typed retryable refusal, never a panic, and the audit stays resumable.
    {
        let home = open_budgeted(&location, server_budget(), false, &execution);
        let starved_budget = ResidencyBudget {
            streaming_window_bytes: 64,
            ..audit_budget
        };
        let tight = home.home.historical_basis_store(starved_budget).unwrap();
        let mut starved = tight
            .resume_cursor_wire(
                &execution,
                &wire_token,
                query.clone(),
                &receipt.schema_version,
            )
            .unwrap();
        let saturated = starved.next_page(&execution, 5).unwrap_err();
        assert!(matches!(
            saturated,
            HistoricalReadDenial::MemoryExhausted { .. }
        ));
        assert_eq!(
            saturated.disposition(),
            Disposition::Retry(RetryHint::AfterBackoff)
        );
        assert_eq!(saturated.denial_class(), DenialClass::Exhausted);
        drop(starved);
        drop(tight);
        crate::durable_run::world::close(home, &execution);
    }

    let home = open_budgeted(&location, server_budget(), false, &execution);
    let store = home.home.historical_basis_store(audit_budget).unwrap();
    let mut resumed = store
        .resume_cursor_wire(&execution, &wire_token, query, &receipt.schema_version)
        .expect("audit resumes after consolidation, index discard and restart");
    let mut combined = first_page;
    combined.extend(drain_cursor(&mut resumed, &execution, 5));
    assert_eq!(
        combined, audited,
        "canonical reconstruction equals the audited ledger"
    );
    drop(resumed);
    drop(store);
    crate::durable_run::world::close(home, &execution);
}
