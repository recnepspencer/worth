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
    inherited_entries: worth_relational::facade::indexes::DerivedIndexEntries,
}

/// Fork gestures, commit and refresh their scoped caches, then archive one and
/// archive and delete another whose descendant inherited its scoped state.
fn retire_gesture_with_refreshed_cache(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) -> Fixture {
    let main = BranchId("main".into());
    let deleted = BranchId("cad-gesture-cancelled".into());
    let archived = BranchId("cad-gesture-archived".into());
    let descendant = BranchId("cad-gesture-descendant".into());
    let entity = commit(runtime, execution, &main, crate::batches::create(1)).entities()[0];
    let index = register_scoped_name_index(runtime);
    refresh_scoped_index(runtime, execution, index, &main);
    for (step, gesture) in [(2, &deleted), (3, &archived)] {
        fork(runtime, execution, &main, gesture);
        commit(
            runtime,
            execution,
            gesture,
            crate::batches::update(entity, step),
        );
        let cached = refresh_scoped_index(runtime, execution, index, gesture);
        assert_eq!(
            &cached.source_branch_id, gesture,
            "fork owns its scoped cache"
        );
    }
    // Keep the descendant at the fork point so its retained head basis actively
    // binds `deleted`'s scoped generation when `deleted` is retired.
    fork(runtime, execution, &deleted, &descendant);
    let (_, descendant_basis) = runtime
        .observe_branch(&runtime.branch_identity(&descendant).unwrap())
        .unwrap();
    let inherited = runtime
        .index_access()
        .read_published_generation_for_observation(
            execution,
            index,
            &descendant_basis.observation(),
        )
        .unwrap()
        .expect("descendant inherits deleted gesture's scoped generation at the fork point");
    assert_eq!(inherited.source_branch_id, deleted);
    let inherited_entries = inherited.entries.clone();
    let lifecycle = runtime.owner_component_services();
    let identity = runtime.branch_identity(&archived).unwrap();
    lifecycle
        .lifecycle_port()
        .archive_branch(execution, &identity)
        .expect("archive gesture");
    retire_branch(runtime, execution, &deleted);
    Fixture {
        main,
        deleted,
        archived,
        descendant,
        entity,
        index,
        inherited_entries,
    }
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
    // the deleted gesture's cache and the descendant's dangling basis are gone.
    assert!(latest(runtime, &execution, fixture.index, &fixture.deleted).is_none());
    {
        let (_, descendant_basis) = runtime
            .observe_branch(&runtime.branch_identity(&fixture.descendant).unwrap())
            .unwrap();
        assert!(
            runtime
                .index_access()
                .read_published_generation_for_observation(
                    &execution,
                    fixture.index,
                    &descendant_basis.observation(),
                )
                .unwrap()
                .is_none(),
            "descendant must not retain a dangling selection to the deleted fork's scoped generation"
        );
    }
    for (branch, before) in [&fixture.main, &fixture.archived].iter().zip(&carried) {
        let after = latest(runtime, &execution, fixture.index, branch)
            .expect("issued branch keeps its scoped cache");
        assert_eq!(after.generation_id, before.generation_id);
        assert_eq!(after.entries, before.entries);
    }
    // Every writable branch still answers an indexed refresh at its head with
    // exact entries matching its branch state.
    let expected_entries = [&carried[0].entries, &fixture.inherited_entries];
    for (branch, expected) in writable.into_iter().zip(expected_entries) {
        let refreshed = refresh_scoped_index(runtime, &execution, fixture.index, branch);
        assert_eq!(refreshed.applicability.branch_id, *branch);
        assert_eq!(&refreshed.entries, expected);
    }
    crate::durable_run::world::close(home, &execution);
}

#[test]
fn deleting_fork_after_cold_reopen_without_index_demand_leaves_home_reopenable() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("cad-gestures-cold-delete");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let main = BranchId("main".into());
    let doomed = BranchId("cad-gesture-cold-cancelled".into());

    // Session 1: checkpoint while `doomed` is live with a refreshed scoped index.
    let (index, entity, main_before) = {
        let home = open_budgeted(&location, budget(), true, &execution);
        let runtime = home.home.relational().runtime();
        let entity = commit(runtime, &execution, &main, crate::batches::create(1)).entities()[0];
        let index = register_scoped_name_index(runtime);
        let main_before = refresh_scoped_index(runtime, &execution, index, &main);
        fork(runtime, &execution, &main, &doomed);
        commit(
            runtime,
            &execution,
            &doomed,
            crate::batches::update(entity, 2),
        );
        let doomed_cached = refresh_scoped_index(runtime, &execution, index, &doomed);
        assert_eq!(doomed_cached.source_branch_id, doomed);
        crate::durable_run::world::close(home, &execution);
        (index, entity, main_before)
    };

    // Session 2: reopen with cold derived indexes, retire `doomed` without
    // demanding or reading indexes, then close through `native_checkpoint_with_policy`.
    {
        let home = open_budgeted(&location, budget(), false, &execution);
        let runtime = home.home.relational().runtime();
        retire_branch(runtime, &execution, &doomed);
        crate::durable_run::world::close(home, &execution);
    }

    // Session 3: reopen and demand derived indexes; the prior cold image must
    // have been filtered rather than carried verbatim across the deletion.
    let home = open_budgeted(&location, budget(), false, &execution);
    let runtime = home.home.relational().runtime();
    assert!(runtime.branch_identity(&doomed).is_err());
    assert!(read_entity(runtime, &execution, &main, entity).is_some());
    assert!(latest(runtime, &execution, index, &doomed).is_none());
    let main_after =
        latest(runtime, &execution, index, &main).expect("main keeps its scoped cache");
    assert_eq!(main_after.generation_id, main_before.generation_id);
    assert_eq!(main_after.entries, main_before.entries);
    let refreshed = refresh_scoped_index(runtime, &execution, index, &main);
    assert_eq!(refreshed.applicability.branch_id, main);
    assert_eq!(refreshed.entries, main_before.entries);
    crate::durable_run::world::close(home, &execution);
}
