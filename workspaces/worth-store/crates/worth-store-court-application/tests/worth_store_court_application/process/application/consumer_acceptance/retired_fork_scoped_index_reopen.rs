//! WORTH CAD gesture branches on a real Directory Home: a fork that committed
//! entities and refreshed its branch-scoped derived index, then was archived and
//! deleted, must not leave its scoped cache in the closing checkpoint. Reopen
//! admits scoped index state only for issued branches, so a leaked entry made
//! the Home permanently unopenable (`Damaged`).
use super::{commit, fork, open_budgeted, read_entity, retire_branch};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectFieldLocator, CanonicalFieldPath, LocatorAuthority};
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::{
    DerivedIndexBuildRequest, DerivedIndexDefinition, DerivedIndexGeneration, DerivedIndexId,
    DerivedIndexKind,
};
use worth_relational::facade::runtime::RelationalRuntime;

fn budget() -> ResidencyBudget {
    ResidencyBudget {
        head_working_set_bytes: 32 * 1024 * 1024,
        historical_working_set_bytes: 32 * 1024 * 1024,
        max_in_flight_fill_bytes: 32 * 1024 * 1024,
        streaming_window_bytes: 32 * 1024,
    }
}

fn register_scoped_name_index(runtime: &RelationalRuntime) -> DerivedIndexId {
    runtime
        .index_authority()
        .register(DerivedIndexDefinition {
            index_id: DerivedIndexId(0),
            name: "cad.gesture.name".into(),
            branch_scoped: true,
            unique_entity_kind: None,
            kind: DerivedIndexKind::EntityField {
                field_locator: AspectFieldLocator::new(
                    LocatorAuthority::Planned,
                    crate::batches::aspect_key("name"),
                    CanonicalFieldPath::single(crate::batches::field_key("name")),
                ),
            },
        })
        .expect("register scoped index")
        .index_id
}

/// Populate `branch`'s scoped cache at its head, as an indexed query refresh does.
fn refresh_scoped_index(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    index: DerivedIndexId,
    branch: &BranchId,
) -> Arc<DerivedIndexGeneration> {
    let (_, basis) = runtime
        .observe_branch(&runtime.branch_identity(branch).unwrap())
        .unwrap();
    let built = runtime.index_authority().build_for_basis(
        execution,
        DerivedIndexBuildRequest {
            source_commit_id: basis.observation().commit_id().unwrap(),
            branch_id: branch.clone(),
            index_ids: vec![index],
        },
        &basis,
    );
    assert!(built.failed_indexes.is_empty(), "{branch:?} index refresh");
    runtime
        .index_access()
        .read_published_generation_for_observation(execution, index, &basis.observation())
        .unwrap()
        .expect("refreshed scoped generation selected at the head")
}

/// The latest scoped generation `branch` authored. Reading it admits the
/// reopened checkpoint's derived index image, and needs no branch observation,
/// which an archived branch refuses.
fn latest(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    index: DerivedIndexId,
    branch: &BranchId,
) -> Option<Arc<DerivedIndexGeneration>> {
    runtime
        .index_access()
        .read_latest_generation(execution, index, branch)
        .unwrap()
}

struct Fixture {
    main: BranchId,
    deleted: BranchId,
    archived: BranchId,
    descendant: BranchId,
    entity: EntityId,
    index: DerivedIndexId,
}

/// Fork gestures, commit and refresh their scoped caches, then archive one and
/// archive and delete another whose descendant inherited its scoped state.
fn retire_gesture_with_refreshed_cache(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) -> Fixture {
    let main = BranchId("main".into());
    let fixture = Fixture {
        deleted: BranchId("cad-gesture-cancelled".into()),
        archived: BranchId("cad-gesture-archived".into()),
        descendant: BranchId("cad-gesture-descendant".into()),
        entity: commit(runtime, execution, &main, crate::batches::create(1)).entities()[0],
        index: register_scoped_name_index(runtime),
        main,
    };
    let Fixture {
        main,
        deleted,
        archived,
        descendant,
        entity,
        index,
    } = &fixture;
    refresh_scoped_index(runtime, execution, *index, main);
    for (step, gesture) in [(2, deleted), (3, archived)] {
        fork(runtime, execution, main, gesture);
        commit(
            runtime,
            execution,
            gesture,
            crate::batches::update(*entity, step),
        );
        let cached = refresh_scoped_index(runtime, execution, *index, gesture);
        assert_eq!(
            &cached.source_branch_id, gesture,
            "fork owns its scoped cache"
        );
    }
    // The descendant's first write carries what the doomed gesture authored.
    fork(runtime, execution, deleted, descendant);
    commit(
        runtime,
        execution,
        descendant,
        crate::batches::update(*entity, 4),
    );
    let lifecycle = runtime.owner_component_services();
    let identity = runtime.branch_identity(archived).unwrap();
    lifecycle
        .lifecycle_port()
        .archive_branch(execution, &identity)
        .expect("archive gesture");
    retire_branch(runtime, execution, deleted);
    fixture
}

#[test]
fn deleted_gesture_scoped_index_cache_leaves_directory_home_reopenable() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("cad-gestures");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let (fixture, values, carried) = {
        let home = open_budgeted(&location, budget(), true, &execution);
        let runtime = home.home.relational().runtime();
        let fixture = retire_gesture_with_refreshed_cache(runtime, &execution);
        // Archived branches stay readable but refuse transactions.
        let writable = [&fixture.main, &fixture.descendant];
        let values =
            writable.map(|branch| read_entity(runtime, &execution, branch, fixture.entity));
        let carried = [&fixture.main, &fixture.archived]
            .map(|branch| latest(runtime, &execution, fixture.index, branch).unwrap());
        crate::durable_run::world::close(home, &execution);
        (fixture, values, carried)
    };
    // The closing checkpoint reopens, in a fresh handle, without `Damaged`.
    let home = open_budgeted(&location, budget(), false, &execution);
    let runtime = home.home.relational().runtime();
    assert!(runtime.branch_identity(&fixture.deleted).is_err());
    assert!(runtime.branch_identity(&fixture.archived).is_ok());
    let writable = [&fixture.main, &fixture.descendant];
    for (branch, value) in writable.iter().zip(&values) {
        assert!(value.is_some());
        assert_eq!(
            &read_entity(runtime, &execution, branch, fixture.entity),
            value
        );
    }
    // Live and archived branches keep their own scoped caches across reopen;
    // the deleted gesture's cache is gone with it.
    assert!(latest(runtime, &execution, fixture.index, &fixture.deleted).is_none());
    for (branch, before) in [&fixture.main, &fixture.archived].iter().zip(&carried) {
        let after = latest(runtime, &execution, fixture.index, branch)
            .expect("issued branch keeps its scoped cache");
        assert_eq!(after.generation_id, before.generation_id);
        assert_eq!(after.entries, before.entries);
    }
    // Every writable branch still answers an indexed refresh at its head.
    for branch in writable {
        let refreshed = refresh_scoped_index(runtime, &execution, fixture.index, branch);
        assert_eq!(refreshed.applicability.branch_id, *branch);
    }
    crate::durable_run::world::close(home, &execution);
}
