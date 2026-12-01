//! Daymark (local desktop app): sustained task editing under a tight desktop
//! `ResidencyBudget`, bounded reopen (`G7`), `O(touched)` local edits as history
//! grows `10x`, a historical audit cursor that survives restart without
//! rebinding to `HEAD`, and history pruning that is final (never `HEAD`) followed
//! by Store maintenance that retires displaced segment generations.
use super::{commit, create_record, fork, member_reads, open_budgeted, retire_and_checkpoint};
use crate::process::application::historical_cursors::drain_cursor;
use worth_execution::report::{Disposition, Reportable};
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::schema::{SchemaId, SchemaVersionId};
use worth_runtime_world::facade::{
    CanonicalKeyDomain, HistoricalBasisRetentionKind, HistoricalQueryContract,
    HistoricalReadDenial, ORDERING_CANONICAL_ASC, PROJECTION_CANONICAL_FULL,
};
use worth_store_application::HistoricalChunkGeometry;

const TASK_LISTS: u32 = 4;
const TASKS_PER_LIST: usize = 3;

fn desktop_budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 96 * 1024,
        historical_working_set_bytes: 128 * 1024,
        max_in_flight_fill_bytes: 128 * 1024,
        streaming_window_bytes: 16 * 1024,
    }
}

/// Seed task lists, one partition per list, and return every task.
fn seed_tasks(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    main: &BranchId,
) -> Vec<EntityId> {
    let mut tasks = Vec::new();
    for list in 1..=TASK_LISTS {
        let mut batch = worth_relational::facade::transactions::WorkerIntentBatch::new(format!(
            "daymark-list-{list}"
        ));
        for task in 0..TASKS_PER_LIST {
            let step = list as usize * 100 + task;
            batch.intents.extend(create_record(step, list, 256).intents);
        }
        tasks.extend(commit(runtime, execution, main, batch).entities());
    }
    tasks
}

#[derive(Debug)]
struct DaymarkCosts {
    reopen_members: u64,
    reopen_commits: u64,
    local_edit_members: u64,
}

fn edit_with_history(task_edits: usize) -> DaymarkCosts {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("daymark");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let tasks = {
        let home = open_budgeted(&location, desktop_budget(), true, &execution);
        let runtime = home.home.relational().runtime();
        let tasks = seed_tasks(runtime, &execution, &main);
        // Sustained editing: every edit commit touches one task, round-robin.
        for edit in 0..task_edits {
            let task = tasks[edit % tasks.len()];
            commit(
                runtime,
                &execution,
                &main,
                crate::batches::update(task, 10_000 + edit),
            );
        }
        home.home.checkpoint(&execution).unwrap();
        crate::durable_run::world::close(home, &execution);
        tasks
    };

    let home = open_budgeted(&location, desktop_budget(), false, &execution);
    let reads = home.home.relational().cold_storage_reads();
    let runtime = home.home.relational().runtime();
    let before_edit = member_reads(&home);
    commit(
        runtime,
        &execution,
        &main,
        crate::batches::update(tasks[0], 99_999),
    );
    let local_edit_members = member_reads(&home) - before_edit;
    let pressure = runtime
        .inspect_what_happened()
        .residency_pressure()
        .unwrap();
    assert!(
        pressure.head_resident_bytes <= desktop_budget().head_working_set_bytes
            && pressure.head_borrowed_bytes == 0,
        "Daymark head working set must stay inside the desktop budget: {pressure:?}"
    );
    crate::durable_run::world::close(home, &execution);
    DaymarkCosts {
        reopen_members: reads.member_reads,
        reopen_commits: reads.commit_reads,
        local_edit_members,
    }
}

#[test]
fn daymark_reopen_and_single_task_edit_stay_bounded_as_task_history_grows_tenfold() {
    let small = edit_with_history(12);
    let large = edit_with_history(120);
    assert!(
        small.reopen_members <= 2 && large.reopen_members == small.reopen_members,
        "Daymark reopen member reads must not grow with history: {small:?} vs {large:?}"
    );
    assert!(
        small.reopen_commits < 16 && large.reopen_commits < 16,
        "Daymark reopen must not replay retained history: {small:?} vs {large:?}"
    );
    assert!(
        large.local_edit_members <= small.local_edit_members + 2,
        "Daymark single-task edit must stay O(touched) across 10x history: {small:?} vs {large:?}"
    );
}

fn audit_query(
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
fn daymark_audit_cursor_resumes_across_restart_never_rebinds_to_head_and_pruned_history_is_final() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("daymark-audit");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let budget = desktop_budget();
    let geometry = HistoricalChunkGeometry {
        rows_per_chunk: 2,
        inline_history_limit: 1,
        continuation_page_versions: 1,
        layered_initial: true,
    };

    // Session 1: audit the task board at one revision, read a page, keep only the wire token.
    let (receipt, wire_token, first_page, audited) = {
        let home = open_budgeted(&location, budget, true, &execution);
        let runtime = home.home.relational().runtime();
        let tasks = seed_tasks(runtime, &execution, &main);
        for (edit, task) in tasks.iter().enumerate() {
            commit(
                runtime,
                &execution,
                &main,
                crate::batches::update(*task, 500 + edit),
            );
        }
        let store = home.home.historical_basis_store(budget).unwrap();
        let receipt = store
            .retain_relational_branch_revision(
                runtime,
                &execution,
                &main,
                SchemaId("daymark.audit".into()),
                SchemaVersionId(1),
                &[KindId(1)],
                &[],
                HistoricalBasisRetentionKind::PinLease,
                geometry,
            )
            .expect("retain audited task revision");
        let query = audit_query(&receipt.schema_version);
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
        let audited = drain_cursor(&mut open(), &execution, 4);
        assert_eq!(audited.len(), tasks.len());
        let mut cursor = open();
        let page = cursor.next_page(&execution, 4).unwrap();
        assert!(page.has_more());
        let wire_token = page.checkpoint_token().encode_wire();
        let first_page = page.into_rows();
        drop(cursor);
        // HEAD moves on: every task is edited again and checkpoint history consolidates.
        for (edit, task) in tasks.iter().enumerate() {
            commit(
                runtime,
                &execution,
                &main,
                crate::batches::update(*task, 900 + edit),
            );
        }
        home.home.checkpoint(&execution).unwrap();
        store.consolidate_basis(receipt.commit_id).unwrap();
        drop(store);
        crate::durable_run::world::close(home, &execution);
        (receipt, wire_token, first_page, audited)
    };

    // Session 2: the token resumes the audited revision exactly, not the new HEAD.
    let query = audit_query(&receipt.schema_version);
    let home = open_budgeted(&location, budget, false, &execution);
    let store = home.home.historical_basis_store(budget).unwrap();
    let mut resumed = store
        .resume_cursor_wire(
            &execution,
            &wire_token,
            query.clone(),
            &receipt.schema_version,
        )
        .expect("audit cursor resumes after restart");
    let mut combined = first_page;
    combined.extend(drain_cursor(&mut resumed, &execution, 4));
    drop(resumed);
    assert_eq!(
        combined, audited,
        "resumed audit equals the audited revision"
    );
    assert!(combined
        .iter()
        .all(|row| !row.payload.windows(9).any(|w| w == b"renamed-9")));

    // Pruning the audit and retiring a scratch branch: history is final, never HEAD.
    let runtime = home.home.relational().runtime();
    let scratch = BranchId("daymark-scratch".into());
    fork(runtime, &execution, &main, &scratch);
    // Scratch writes inline-sized partitions exclusive to `scratch` in one
    // batch, so its checkpoint members occupy dedicated inline segment pages
    // that become sparse and return when `scratch` retires.
    let mut batch =
        worth_relational::facade::transactions::WorkerIntentBatch::new("daymark-scratch");
    for step in 0..16 {
        batch
            .intents
            .extend(create_record(700 + step, 5 + step as u32, 3000).intents);
    }
    commit(runtime, &execution, &scratch, batch);
    // WAL-first commits reach the record family only at checkpoint: publish
    // the scratch commits while the audit basis is still live so the footprint
    // before pruning and retirement holds their segment space.
    super::checkpoint(&home, &execution);
    store.prune_basis(receipt.commit_id).unwrap();
    let denial = store
        .resume_cursor_wire(&execution, &wire_token, query, &receipt.schema_version)
        .err()
        .expect("pruned audit refuses");
    assert_eq!(
        denial,
        HistoricalReadDenial::HistoryUnavailable {
            commit_id: receipt.commit_id
        }
    );
    assert_eq!(denial.disposition(), Disposition::Final);
    drop(store);
    let space = retire_and_checkpoint(&home, &location, &[scratch.clone()], &execution);
    eprintln!("Daymark segment bytes across scratch retirement: {space:?}");
    space.assert_segments_returned("Daymark scratch retirement and audit pruning");
    crate::durable_run::world::close(home, &execution);
}
