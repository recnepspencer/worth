//! Branch retirement returns space through ordinary Home checkpoints while
//! every live owner keeps its data: the head branch, a live sibling sharing the
//! retired branch's ancestors, an `Expiring` whole-Home pin with a nested
//! grandchild lease, and a retained audit basis read through a historical
//! cursor. A crash after the retirement and its maintenance (no clean close)
//! resurrects nothing: the retired name stays retired and every survivor reads
//! exactly as before.
use super::{
    checkpoint, commit, create_record, fork, open_budgeted, read_entity, retire_and_checkpoint,
};
use crate::process::application::historical_cursors::drain_cursor;
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::schema::{SchemaId, SchemaVersionId};
use worth_runtime_world::facade::{
    CanonicalKeyDomain, HistoricalBasisRetentionKind, HistoricalQueryContract, LeaseState,
    NestedDropPolicy, PinId, PinScope, PinSpec, RuntimeWorldRetentionPort, ORDERING_CANONICAL_ASC,
    PROJECTION_CANONICAL_FULL,
};
use worth_store_application::HistoricalChunkGeometry;

fn budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 128 * 1024,
        historical_working_set_bytes: 128 * 1024,
        max_in_flight_fill_bytes: 128 * 1024,
        streaming_window_bytes: 16 * 1024,
    }
}

fn overlay(scope: u64, parent: Option<PinId>) -> PinSpec {
    PinSpec {
        scope: PinScope::new(scope),
        parent_pin: parent,
        nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
    }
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

/// What every survivor must still read after retirement, crash and reopen.
struct Survivors {
    main: Vec<(EntityId, Option<String>)>,
    sibling: (EntityId, Option<String>),
}

impl Survivors {
    fn assert_exact(&self, home: &super::WorldHome, execution: &ExecutionRequest<'_, '_>) {
        let runtime = home.home.relational().runtime();
        let main = BranchId("main".into());
        for (entity, value) in &self.main {
            assert_eq!(&read_entity(runtime, execution, &main, *entity), value);
        }
        let sibling = BranchId("sibling".into());
        let (entity, value) = &self.sibling;
        assert_eq!(&read_entity(runtime, execution, &sibling, *entity), value);
        assert!(
            runtime
                .branch_identity(&BranchId("scratch".into()))
                .is_err(),
            "the retired branch name stays retired"
        );
    }
}

#[test]
fn retired_branch_space_returns_while_siblings_pins_leases_and_audit_basis_survive_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("space-return");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let geometry = HistoricalChunkGeometry {
        rows_per_chunk: 2,
        inline_history_limit: 1,
        continuation_page_versions: 1,
        layered_initial: true,
    };
    let (survivors, receipt, audited, parent_id, pinned) = {
        let home = open_budgeted(&location, budget(), true, &execution);
        let runtime = home.home.relational().runtime();
        let mut entities = Vec::new();
        for step in 0..6 {
            entities
                .extend(commit(runtime, &execution, &main, create_record(step, 1, 128)).entities());
        }
        let store = home.home.historical_basis_store(budget()).unwrap();
        let receipt = store
            .retain_relational_branch_revision(
                runtime,
                &execution,
                &main,
                SchemaId("space.audit".into()),
                SchemaVersionId(1),
                &[KindId(1)],
                &[],
                HistoricalBasisRetentionKind::PinLease,
                geometry,
            )
            .expect("retain audited revision");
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
        let audited = drain_cursor(&mut open(), &execution, 4);
        assert_eq!(audited.len(), entities.len());
        // A live sibling shares every ancestor the scratch branch will share.
        let sibling = BranchId("sibling".into());
        fork(runtime, &execution, &main, &sibling);
        commit(
            runtime,
            &execution,
            &sibling,
            crate::batches::update(entities[0], 41),
        );
        for (edit, entity) in entities.iter().enumerate() {
            commit(
                runtime,
                &execution,
                &main,
                crate::batches::update(*entity, 500 + edit),
            );
        }
        checkpoint(&home, &execution);
        let retention = home.home.frontier_retention();
        let parent = retention
            .capture_and_pin_frontier(overlay(1, None))
            .unwrap();
        let pinned = parent.manifest().clone();
        let child = retention
            .capture_and_pin_frontier(overlay(2, Some(parent.pin_id())))
            .unwrap();
        let grandchild = retention
            .capture_and_pin_frontier(overlay(3, Some(child.pin_id())))
            .unwrap();
        assert_eq!(
            retention.expire_lease(parent.pin_id()).unwrap().state(),
            LeaseState::Expiring
        );
        let scratch = BranchId("scratch".into());
        fork(runtime, &execution, &main, &scratch);
        // Scratch rows fill multiple inline segment pages of their own, so
        // their retirement has whole pages to return after collapse and dedup.
        for step in 0..16 {
            commit(
                runtime,
                &execution,
                &scratch,
                create_record(900 + step, 2, 2048),
            );
        }
        // WAL-first commits reach the record family only at checkpoint:
        // publish the scratch commits so the footprint before retirement
        // holds their segment space.
        checkpoint(&home, &execution);
        let space = retire_and_checkpoint(&home, &location, &[scratch], &execution);
        eprintln!("space-return segment bytes across scratch retirement: {space:?}");
        space.assert_segments_returned("scratch retirement under live pins, leases and siblings");
        let survivors = Survivors {
            main: entities
                .iter()
                .map(|entity| (*entity, read_entity(runtime, &execution, &main, *entity)))
                .collect(),
            sibling: (
                entities[0],
                read_entity(runtime, &execution, &sibling, entities[0]),
            ),
        };
        assert!(survivors.main.iter().all(|(_, value)| value.is_some()));
        assert!(survivors
            .sibling
            .1
            .as_deref()
            .is_some_and(|value| value.contains("renamed-41")));
        survivors.assert_exact(&home, &execution);
        assert!(
            grandchild.read_pinned_manifest().is_ok(),
            "grandchild lease reads exactly"
        );
        assert_eq!(retention.pinned_manifest(parent.pin_id()).unwrap(), pinned);
        assert_eq!(drain_cursor(&mut open(), &execution, 4), audited);
        let parent_id = parent.into_catalog_pin().0;
        let _ = (child.into_catalog_pin(), grandchild.into_catalog_pin());
        drop((store, retention));
        // Crash: no clean close after retirement and its maintenance.
        drop(home);
        (survivors, receipt, audited, parent_id, pinned)
    };

    let home = open_budgeted(&location, budget(), false, &execution);
    survivors.assert_exact(&home, &execution);
    let retention = home.home.frontier_retention();
    assert_eq!(retention.lease_state(parent_id), Some(LeaseState::Expiring));
    assert_eq!(retention.pinned_manifest(parent_id).unwrap(), pinned);
    let store = home.home.historical_basis_store(budget()).unwrap();
    let mut resumed = store
        .open_historical_cursor(
            &execution,
            receipt.commit_id,
            receipt.root_semantic_commitment,
            audit_query(&receipt.schema_version),
            &receipt.schema_version,
        )
        .expect("retained audit basis survives retirement, maintenance and crash");
    assert_eq!(drain_cursor(&mut resumed, &execution, 4), audited);
    drop(resumed);
    // Maintenance after reopen keeps every survivor exact.
    checkpoint(&home, &execution);
    survivors.assert_exact(&home, &execution);
    assert_eq!(retention.pinned_manifest(parent_id).unwrap(), pinned);
    drop((store, retention));
    crate::durable_run::world::close(home, &execution);
}
