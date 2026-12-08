//! A retired branch's own sealed data leaves the Home directory.
//!
//! The scratch branch is checkpointed before it is retired, so its records
//! are sealed members on disk (inline pages and arena extents), not tail
//! copies an ordinary append would have superseded anyway. Retiring it and
//! running ordinary Home checkpoints must shrink the record segment and arena
//! families below their size before retirement, keep shrinking or holding
//! steady without pins, and survive a crash: every survivor reads exactly as
//! before and the retired name stays retired. A retained historical basis on
//! the retired branch keeps every row it reaches through retirement,
//! repacking, arena evacuation, a crash and reopen.
use super::{
    checkpoint, commit, create_record, footprint, fork, open_budgeted, read_entity,
    retire_and_checkpoint, Footprint,
};
use crate::process::application::historical_cursors::drain_cursor;
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::schema::{SchemaId, SchemaVersionId};
use worth_relational::facade::transactions::WorkerIntentBatch;
use worth_runtime_world::facade::{
    CanonicalKeyDomain, HistoricalBasisRetentionKind, HistoricalQueryContract,
    ORDERING_CANONICAL_ASC, PROJECTION_CANONICAL_FULL,
};
use worth_store_application::HistoricalChunkGeometry;

fn budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 512 * 1024,
        historical_working_set_bytes: 512 * 1024,
        max_in_flight_fill_bytes: 512 * 1024,
        streaming_window_bytes: 16 * 1024,
    }
}

/// `count` entity creates in one batch, each carrying `payload` distinct
/// bytes. Values share no long runs, so the canonical frame's deduplicated
/// carriage still stores every one of them on disk.
fn creates(first: usize, count: usize, partition: u32, payload: usize) -> WorkerIntentBatch {
    let record = |step: usize| {
        let mut batch = create_record(step, partition, 0);
        let worth_relational::facade::transactions::MutationIntent::Create(
            worth_relational::facade::transactions::CreateIntent::Entity(spec),
        ) = &mut batch.intents[0]
        else {
            panic!("entity create batch");
        };
        spec.fields = crate::batches::field_patch("name", &distinct_value(step, payload));
        batch
    };
    let mut batch = record(first);
    for step in first + 1..first + count {
        batch.intents.extend(record(step).intents);
    }
    batch
}

fn distinct_value(step: usize, len: usize) -> String {
    let mut state = (step as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut value = format!("rec-{step}-");
    while value.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        value.push(char::from(b'a' + (state % 26) as u8));
    }
    value
}

/// Main's entities and their values, read at the head of `main`.
fn read_main(
    home: &super::WorldHome,
    execution: &ExecutionRequest<'_, '_>,
    entities: &[EntityId],
) -> Vec<(EntityId, Option<String>)> {
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    entities
        .iter()
        .map(|entity| (*entity, read_entity(runtime, execution, &main, *entity)))
        .collect()
}

/// Authors a substantial scratch branch beside `main` and seals it with an
/// ordinary checkpoint. Returns main's entities.
fn seal_scratch(home: &super::WorldHome, execution: &ExecutionRequest<'_, '_>) -> Vec<EntityId> {
    let runtime = home.home.relational().runtime();
    let main = BranchId("main".into());
    let entities = commit(runtime, execution, &main, creates(0, 8, 1, 256)).entities();
    checkpoint(home, execution);
    let scratch = BranchId("scratch".into());
    fork(runtime, execution, &main, &scratch);
    for round in 0..6 {
        commit(
            runtime,
            execution,
            &scratch,
            creates(1_000 + round * 24, 24, 2, 1_024),
        );
    }
    checkpoint(home, execution);
    entities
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
fn retired_branch_sealed_records_and_extents_leave_the_home_and_survive_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("sealed-branch-space");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let (main, steady) = {
        let home = open_budgeted(&location, budget(), true, &execution);
        let entities = seal_scratch(&home, &execution);
        let main = read_main(&home, &execution, &entities);
        let space =
            retire_and_checkpoint(&home, &location, &[BranchId("scratch".into())], &execution);
        eprintln!("sealed scratch footprint across retirement: {space:?}");
        space.assert_returned("retiring a sealed scratch branch");
        assert_eq!(read_main(&home, &execution, &entities), main);
        // Without pins, ordinary checkpoints reach a steady footprint: each
        // one writes a new checkpoint value, and repacking and compaction
        // return the replaced ones, so the footprint oscillates around a
        // bound instead of growing by every checkpoint's writes.
        let runtime = home.home.relational().runtime();
        let mut rounds = Vec::<Footprint>::new();
        for round in 0..12 {
            commit(
                runtime,
                &execution,
                &BranchId("main".into()),
                crate::batches::update(entities[round % entities.len()], 700 + round),
            );
            checkpoint(&home, &execution);
            rounds.push(footprint(&location));
        }
        eprintln!("steady footprint across checkpoints: {rounds:?}");
        let peak = |window: &[Footprint]| window.iter().map(|round| round.total()).max().unwrap();
        let trough = |window: &[Footprint]| window.iter().map(|round| round.total()).min().unwrap();
        // Each checkpoint writes a full checkpoint value (hundreds of KiB);
        // compaction peaks and settled troughs trend upward by at most what
        // the rounds themselves keep live, their retained commit history:
        // every checkpoint value grows about 7.5 KB per round (a peak holds
        // two of them) and the segment files grow with each round's 5.6 KB
        // canonical commit record, at up to twice its live bytes under the
        // half-live repack rule and in 16 KiB pages. Measured: peaks rise
        // about 36 KB and troughs about 20 KB per checkpoint.
        let slack = |checkpoints: u64| checkpoints * 40 * 1024;
        assert!(
            peak(&rounds[8..]) <= peak(&rounds[4..8]) + slack(4)
                && trough(&rounds[8..]) <= trough(&rounds[..4]) + slack(8),
            "ordinary checkpoints without pins stay bounded: {rounds:?}"
        );
        let main = read_main(&home, &execution, &entities);
        // Crash: no clean close after retirement and its maintenance.
        drop(home);
        (main, rounds[11])
    };
    let home = open_budgeted(&location, budget(), false, &execution);
    let entities = main.iter().map(|(entity, _)| *entity).collect::<Vec<_>>();
    assert_eq!(read_main(&home, &execution, &entities), main);
    let runtime = home.home.relational().runtime();
    assert!(runtime
        .branch_identity(&BranchId("scratch".into()))
        .is_err());
    // Reopen advances the Home descriptor incarnation by one 16 KiB inline
    // page without growing arena footprint or reviving retired branch data.
    let reopened = footprint(&location);
    assert!(
        reopened.arenas <= steady.arenas && reopened.segments <= steady.segments + 16 * 1024,
        "reopen footprint stays bounded by one descriptor page: reopened={reopened:?} steady={steady:?}"
    );
    checkpoint(&home, &execution);
    assert_eq!(read_main(&home, &execution, &entities), main);
    crate::durable_run::world::close(home, &execution);
}

#[test]
fn interleaved_commit_between_arena_evacuation_and_reclaim_retires_emptied_arena() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("interleaved-arena-retire");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open_budgeted(&location, budget(), true, &execution);
    let entities = seal_scratch(&home, &execution);
    let runtime = home.home.relational().runtime();
    super::retire_branch(runtime, &execution, &BranchId("scratch".into()));
    let before = footprint(&location);
    for step in 0..5 {
        // Interleave a foreground commit on `main` right before each checkpoint
        // so root generations advance across sliced evacuation and reclamation.
        commit(
            runtime,
            &execution,
            &BranchId("main".into()),
            crate::batches::update(entities[step % entities.len()], 900 + step),
        );
        checkpoint(&home, &execution);
    }
    let after = footprint(&location);
    assert!(
        after.arenas < before.arenas,
        "emptied arena must retire despite interleaved commits: before={before:?} after={after:?}"
    );
    crate::durable_run::world::close(home, &execution);
}

#[test]
fn a_retained_basis_on_a_retired_branch_keeps_every_row_through_repack_and_crash() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("retained-retired-basis");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let geometry = HistoricalChunkGeometry {
        rows_per_chunk: 4,
        inline_history_limit: 1,
        continuation_page_versions: 1,
        layered_initial: true,
    };
    let (receipt, audited) = {
        let home = open_budgeted(&location, budget(), true, &execution);
        seal_scratch(&home, &execution);
        let runtime = home.home.relational().runtime();
        let store = home.home.historical_basis_store(budget()).unwrap();
        let receipt = store
            .retain_relational_branch_revision(
                runtime,
                &execution,
                &BranchId("scratch".into()),
                SchemaId("scratch.audit".into()),
                SchemaVersionId(1),
                &[KindId(1)],
                &[],
                HistoricalBasisRetentionKind::PinLease,
                geometry,
            )
            .expect("retain the scratch revision");
        let open = || {
            store
                .open_historical_cursor(
                    &execution,
                    receipt.commit_id,
                    receipt.root_semantic_commitment,
                    audit_query(&receipt.schema_version),
                    &receipt.schema_version,
                )
                .unwrap()
        };
        let audited = drain_cursor(&mut open(), &execution, 8);
        assert!(
            audited.len() >= 6 * 24,
            "the basis reaches the scratch rows"
        );
        retire_and_checkpoint(&home, &location, &[BranchId("scratch".into())], &execution);
        checkpoint(&home, &execution);
        assert_eq!(drain_cursor(&mut open(), &execution, 8), audited);
        drop(open);
        drop(store);
        // Crash: no clean close.
        drop(home);
        (receipt, audited)
    };
    let home = open_budgeted(&location, budget(), false, &execution);
    let store = home.home.historical_basis_store(budget()).unwrap();
    let mut resumed = store
        .open_historical_cursor(
            &execution,
            receipt.commit_id,
            receipt.root_semantic_commitment,
            audit_query(&receipt.schema_version),
            &receipt.schema_version,
        )
        .expect("the retained basis outlives its branch, repacking and a crash");
    assert_eq!(drain_cursor(&mut resumed, &execution, 8), audited);
    drop(resumed);
    checkpoint(&home, &execution);
    let mut again = store
        .open_historical_cursor(
            &execution,
            receipt.commit_id,
            receipt.root_semantic_commitment,
            audit_query(&receipt.schema_version),
            &receipt.schema_version,
        )
        .unwrap();
    assert_eq!(drain_cursor(&mut again, &execution, 8), audited);
    drop(again);
    drop(store);
    crate::durable_run::world::close(home, &execution);
}
