// Authoritative Milestone 4 DX reference (`plans/database-foundation/milestone-4.md` §8),
// written against the real public WORTH crates and executed by
// `store_m4_spike/tests/dx_reference_compile_pass.rs`.
//
// §8 proposes a `Home<P>` / `Request` facade that has not shipped. Until it does,
// the same contracts are reached through the owners that exist today: a
// `RelationalRuntime` configured with a `ResidencyBudget`, the retained-basis
// historical store, Store's bounded `ValueReader`, and World's retention port.

use std::fmt::Debug;

use worth_execution::report::{Disposition, Reportable, RetryHint};
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::{BranchId, CommitId};
use worth_relational::facade::mvcc::{RelationalPublicationOutcome, RelationalTransactionIntent};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::WorkerIntentBatch;
use worth_relational_storage::internal_port::storage::residency::chunked::member_io::ChunkMemberSource;
use worth_relational_storage::internal_port::storage::residency::chunked::value_reader::{
    open_value_reader, ValueLocator, ValueReadError,
};
use worth_relational_storage::internal_port::storage::residency::working_set::WorkingSetAccountant;
use worth_runtime_world::facade::{
    HistoricalBasisRow, HistoricalQueryContract, HistoricalReadDenial, LeaseState,
    NestedDropPolicy, PinScope, PinSpec, RetentionPortDenial, RuntimeWorldRetentionPort,
    SchemaVersionIdentity,
};
use worth_store_application::MemoryHistoricalBasisStore;

/// Owner refusals that do not yet share one `Reportable` story travel boxed.
pub type Stop = Box<dyn Debug + Send + Sync>;

fn stop<E: Debug + Send + Sync + 'static>(error: E) -> Stop {
    Box::new(error)
}

/// The one budget an application declares. Head and historical reads have
/// separate pools; cold fills and large-value windows are capped.
pub fn desktop_budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 32 * 1024 * 1024,
        historical_working_set_bytes: 8 * 1024 * 1024,
        max_in_flight_fill_bytes: 4 * 1024 * 1024,
        streaming_window_bytes: 256 * 1024,
    }
}

// === 1. Bounded large-value streaming under the declared budget ===
// The window is charged to the in-flight fill ledger before it is allocated;
// slices are borrowed from the reader, and the final read verifies the digest.
pub fn stream_large_value(
    accountant: &std::sync::Arc<WorkingSetAccountant>,
    source: &dyn ChunkMemberSource,
    locator: ValueLocator,
    mut consume: impl FnMut(&[u8]),
) -> Result<u64, ValueReadError> {
    let mut reader = open_value_reader(accountant, source, locator)?;
    let mut streamed = 0;
    while let Some(window) = reader.next_window()? {
        streamed += window.len() as u64;
        consume(window);
    }
    Ok(streamed)
}

// === 2. O(1) durable branching, concurrent preparation, archive and delete ===
/// Commit one batch on `branch` and release its snapshot.
pub fn commit(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    branch: &BranchId,
    batch: WorkerIntentBatch,
) -> Result<(), Stop> {
    let identity = runtime.branch_identity(branch).map_err(stop)?;
    let (_, basis) = runtime.observe_branch(&identity).map_err(stop)?;
    let mut transaction = runtime
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .map_err(stop)?;
    transaction
        .push_batch(
            batch,
            worth_execution::ExecutionAllocationPolicy::SystemAllocation,
        )
        .map_err(stop)?;
    let committed = transaction.commit(execution, runtime).map_err(stop)?;
    runtime
        .snapshots()
        .release_snapshot(&committed.snapshot)
        .map_err(stop)?;
    Ok(())
}

pub fn branch_lifecycle(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    (main, base): (&BranchId, WorkerIntentBatch),
    (option_a, edit_a): (&BranchId, WorkerIntentBatch),
    (option_b, edit_b): (&BranchId, WorkerIntentBatch),
) -> Result<(), Stop> {
    commit(runtime, execution, main, base)?;
    // A fork shares the source root; it copies no data.
    for option in [option_a, option_b] {
        let (_, source) = runtime.observe_fork_source(main).map_err(stop)?;
        runtime
            .fork_branch(execution, option.clone(), source)
            .map_err(stop)?;
    }
    // Independent branches prepare at the same time; there is no whole-Store
    // preparation lock. Publication revalidates each onto the Home frontier.
    let prepared = std::thread::scope(|scope| {
        let prepare = |branch: &BranchId, edit: WorkerIntentBatch| {
            let branch = branch.clone();
            scope.spawn(move || -> Result<_, Stop> {
                let identity = runtime.branch_identity(&branch).map_err(stop)?;
                let (_, basis) = runtime.observe_branch(&identity).map_err(stop)?;
                let mut transaction = runtime
                    .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                    .map_err(stop)?;
                transaction
                    .push_batch(
                        edit,
                        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                    )
                    .map_err(stop)?;
                runtime
                    .prepare_branch_transaction(execution, transaction)
                    .map_err(stop)
            })
        };
        let a = prepare(option_a, edit_a);
        let b = prepare(option_b, edit_b);
        [a.join().expect("prepare a"), b.join().expect("prepare b")]
    });
    for candidate in prepared {
        match runtime
            .publication_port()
            .compare_and_publish(execution, candidate?)
        {
            RelationalPublicationOutcome::Performed(performed) => {
                let settled = runtime
                    .settle_performed_publication(performed)
                    .map_err(stop)?;
                runtime
                    .snapshots()
                    .release_snapshot(&settled.snapshot)
                    .map_err(stop)?;
            }
            refused => return Err(stop(refused)),
        }
    }
    // Archive keeps the root readable and refuses writes; delete retires the
    // name for good and drops the root's protection without touching siblings.
    let lifecycle = runtime.owner_component_services().lifecycle_port();
    let archived = runtime.branch_identity(option_a).map_err(stop)?;
    lifecycle
        .archive_branch(execution, &archived)
        .map_err(stop)?;
    let deleted = runtime.branch_identity(option_b).map_err(stop)?;
    lifecycle
        .archive_branch(execution, &deleted)
        .map_err(stop)?;
    lifecycle.delete_branch(execution, &deleted).map_err(stop)?;
    Ok(())
}

// === 3. A resumable historical cursor across mutation and restart ===
/// What a server does with a historical read refusal: every variant has an
/// owner-chosen disposition, and none rebinds to the current head.
pub fn respond(denial: &HistoricalReadDenial) -> Disposition {
    match denial {
        HistoricalReadDenial::HistoryUnavailable { .. } => {
            debug_assert_eq!(denial.disposition(), Disposition::Final); // HTTP 410
        }
        HistoricalReadDenial::MemoryExhausted { .. } => {
            debug_assert_eq!(
                denial.disposition(),
                Disposition::Retry(RetryHint::AfterBackoff)
            );
        }
        HistoricalReadDenial::RequestStopped
        | HistoricalReadDenial::UnsupportedHistoricalMeaning { .. }
        | HistoricalReadDenial::MalformedToken(_)
        | HistoricalReadDenial::CorruptStorage { .. } => {}
    }
    denial.disposition()
}

pub struct AuditBasis<'a> {
    pub commit_id: CommitId,
    pub commitment: [u8; 32],
    pub query: &'a HistoricalQueryContract,
    pub schema: &'a SchemaVersionIdentity,
}

/// Read one page, keep only the opaque `whc1_...` token, restart, and resume.
/// Returns the restarted store and every audited row in canonical order.
pub fn resumable_audit(
    store: &MemoryHistoricalBasisStore,
    execution: &ExecutionRequest<'_, '_>,
    basis: &AuditBasis<'_>,
    budget: ResidencyBudget,
) -> Result<(MemoryHistoricalBasisStore, Vec<HistoricalBasisRow>), HistoricalReadDenial> {
    let mut cursor = store.open_historical_cursor(
        execution,
        basis.commit_id,
        basis.commitment,
        basis.query.clone(),
        basis.schema,
    )?;
    let page = cursor.next_page(execution, 2)?;
    let token = page.checkpoint_token().encode_wire();
    let mut rows = page.into_rows();
    drop(cursor); // releases the reader loan; the token keeps no durable hold

    let restarted = store.simulate_restart(budget);
    let mut resumed =
        restarted.resume_cursor_wire(execution, &token, basis.query.clone(), basis.schema)?;
    loop {
        let page = resumed.next_page(execution, 2)?;
        let more = page.has_more();
        rows.extend(page.into_rows());
        if !more {
            break;
        }
    }
    drop(resumed);
    Ok((restarted, rows))
}

// === 4. Residency observation and released history ===
/// Pruning releases the basis; its token then refuses `HistoryUnavailable`.
pub fn release_history(
    store: &MemoryHistoricalBasisStore,
    execution: &ExecutionRequest<'_, '_>,
    basis: &AuditBasis<'_>,
) -> Result<Disposition, HistoricalReadDenial> {
    let pressure = store.residency_snapshot();
    debug_assert_eq!(
        pressure.historical_borrowed_bytes, 0,
        "no loan outlives its cursor"
    );
    store.prune_basis(basis.commit_id)?;
    let denial = store
        .open_historical_cursor(
            execution,
            basis.commit_id,
            basis.commitment,
            basis.query.clone(),
            basis.schema,
        )
        .err()
        .expect("pruned history is unavailable");
    Ok(respond(&denial))
}

// === 5. Owner-to-owner seam: whole-Home pins (Semantic Git Phase 2) ===
/// O(1) capture of the whole frontier (including `product_map_root`), a nested
/// grandchild that outlives its parent's expiry, and uniform dispositions.
pub fn nested_fork_pins(
    retention: &dyn RuntimeWorldRetentionPort,
) -> Result<Disposition, RetentionPortDenial> {
    let spec = |scope, parent_pin| PinSpec {
        scope: PinScope::new(scope),
        parent_pin,
        nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
    };
    let parent = retention.capture_and_pin_frontier(spec(1, None))?;
    debug_assert!(parent.manifest().product_map_root().root_generation() > 0);
    let child = retention.capture_and_pin_frontier(spec(2, Some(parent.pin_id())))?;
    let grandchild = retention.capture_and_pin_frontier(spec(3, Some(child.pin_id())))?;

    // The parent fences new loans now and keeps every root its overlays read.
    let transition = retention.expire_lease(parent.pin_id())?;
    debug_assert_eq!(transition.state(), LeaseState::Expiring);
    let fenced = parent.read_pinned_manifest().err();
    let read = grandchild.read_pinned_manifest();
    let parent_pin = parent.pin_id();
    drop((grandchild, child));
    debug_assert_eq!(retention.lease_state(parent_pin), Some(LeaseState::Expired));
    drop(parent);
    match (read, fenced) {
        (Ok(manifest), Some(RetentionPortDenial::LeaseExpired)) => {
            debug_assert!(manifest.product_map_root().root_generation() > 0);
            Ok(RetentionPortDenial::LeaseExpired.disposition())
        }
        (Err(denial), _) => Ok(denial.disposition()),
        (Ok(_), other) => Err(other.unwrap_or(RetentionPortDenial::PinNotFound)),
    }
}
