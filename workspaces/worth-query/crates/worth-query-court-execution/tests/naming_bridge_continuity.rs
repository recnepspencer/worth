//! Public persistent-name selection across face lifecycle transitions.

use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_naming::{NameSelection, ResolvedName};
use worth_query_execution_naming::facade::NameReadDependencies;
use worth_relational::facade::identity::EntityId;

use crate::naming_bridge_planning::lifecycle_face_runtime;
use crate::naming_execution_fixture::{execution_lease_for_workers, CadNamingSchema, Face};
use crate::naming_tracked_world::{NamedFace, Rebirth, TrackedWorld};

/// What public name resolution says `held` designates at the head.
fn resolved(
    world: &TrackedWorld,
    execution: &ExecutionRequest<'_, '_>,
    held: &NamedFace,
) -> Vec<EntityId> {
    let head = world.head();
    let resolved = world
        .reader(execution, &head)
        .resolve_entity::<CadNamingSchema, Face>(
            &held.name,
            &NameSelection::AllDescendants,
            &mut NameReadDependencies::new(),
        );
    match resolved.expect("held name resolves") {
        ResolvedName::Exact(entity) => vec![entity],
        ResolvedName::Plural(entities) => entities,
        ResolvedName::Retired { .. } => Vec::new(),
    }
}

fn assert_selection(
    world: &TrackedWorld,
    execution: ExecutionRequest<'_, '_>,
    prior: &NamedFace,
    expected: &[EntityId],
) {
    let mut actual = resolved(world, &execution, prior);
    actual.sort_unstable();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(actual, expected, "selection holding {prior:?}");
}

#[test]
fn named_selection_follows_preserve_split_keep_parent_merge_and_retirement() {
    let lease = execution_lease_for_workers(2);
    let execution = ExecutionRequest::leased(&lease);
    let world = TrackedWorld::with_runtime(lifecycle_face_runtime());
    let (seeded, _) = world.seed(&execution, "occ.seed", &["f1"]);
    let f1 = seeded[0];
    assert_selection(&world, execution, &f1, &[f1.id]);

    let (pieces, _) = world.split(&execution, f1, "occ.cut", &[("a", 1), ("b", 2)]);
    let (a, b) = (pieces[0], pieces[1]);
    assert_selection(&world, execution, &f1, &[a.id, b.id]);

    world.merge_keeping(&execution, a, b);
    assert_selection(&world, execution, &b, &[a.id]);
    assert_selection(&world, execution, &a, &[a.id]);
    assert_selection(&world, execution, &f1, &[a.id]);

    world.retire(&execution, a);
    assert_selection(&world, execution, &a, &[]);
    assert_selection(&world, execution, &f1, &[]);
}

#[test]
fn named_selection_reports_one_live_successor_as_single_whatever_the_path() {
    let lease = execution_lease_for_workers(2);
    let execution = ExecutionRequest::leased(&lease);
    let world = TrackedWorld::with_runtime(lifecycle_face_runtime());

    let (seeded, _) = world.seed(&execution, "occ.one", &["g"]);
    let (only, _) = world.split(&execution, seeded[0], "occ.cut.one", &[("c", 1)]);
    assert_selection(&world, execution, &seeded[0], &[only[0].id]);

    let (seeded, _) = world.seed(&execution, "occ.pair", &["h"]);
    let (pair, _) = world.split(&execution, seeded[0], "occ.cut.pair", &[("x", 1), ("y", 2)]);
    world.retire(&execution, pair[1]);
    assert_selection(&world, execution, &seeded[0], &[pair[0].id]);
    assert_selection(&world, execution, &pair[1], &[]);

    let (parents, _) = world.seed(&execution, "occ.mint", &["p", "q"]);
    let (minted, _) = world.merge_minting(&execution, parents[0], parents[1], "m");
    assert_selection(&world, execution, &parents[0], &[minted.id]);
    assert_selection(&world, execution, &parents[1], &[minted.id]);

    let (seeded, _) = world.seed(&execution, "occ.regen", &["r"]);
    let (regenerated, _) = world.rebirth(
        &execution,
        seeded[0],
        ("occ.regen", "r", "r2"),
        Rebirth::Regenerate,
    );
    assert_eq!(
        regenerated.name, seeded[0].name,
        "regeneration keeps the name"
    );
    assert_selection(&world, execution, &seeded[0], &[regenerated.id]);

    let (seeded, _) = world.seed(&execution, "occ.restore", &["s"]);
    world.retire(&execution, seeded[0]);
    assert_selection(&world, execution, &seeded[0], &[]);
    let (restored, restore) = world.rebirth(
        &execution,
        seeded[0],
        ("occ.restore", "s", "s2"),
        Rebirth::Restore,
    );
    assert_eq!(
        restored.name, seeded[0].name,
        "restoration revives the retired name"
    );
    assert_selection(&world, execution, &restored, &[restored.id]);
    assert_selection(&world, execution, &seeded[0], &[restored.id]);
}
