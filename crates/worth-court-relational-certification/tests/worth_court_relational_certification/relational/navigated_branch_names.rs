//! Persistent names and groups follow a branch head that navigates back and
//! forth among its own retained commits: an undone commit's names are gone,
//! a redo restores the exact handles, a commit authored from an undone head
//! never sees the undone names, and a checkpoint captured while undone
//! reopens with the head's names and keeps the undone ones for a redo.
use crate::cost::relational::composed_world::World;
use worth_execution::{CancellationToken, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::lineage::{
    PersistentNameKey, PersistentNameResolution, PersistentNameSelection, PersistentNameTarget,
};

const GROUP_SCHEME: &str = "probe.loop";

fn host() -> SerialRequest {
    SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationToken::new(),
        None,
    )
}

fn navigate(
    world: &World,
    expected: &AdmittedRelationalBranchBasis,
    target: &AdmittedRelationalBranchBasis,
) -> AdmittedRelationalBranchBasis {
    let host = host();
    world
        .runtime
        .owner_component_services()
        .lifecycle_port()
        .navigate_branch(&ExecutionRequest::serial(&host), expected, target)
        .unwrap()
}

/// The live entity `key`'s authored name designates at `basis`, if any.
fn live(world: &World, basis: &AdmittedRelationalBranchBasis, key: &str) -> Option<EntityId> {
    let host = host();
    let name = PersistentNameKey::Entity(World::authored_name(key));
    world
        .runtime
        .with_persistent_names_at_observation(
            &ExecutionRequest::serial(&host),
            &basis.observation(),
            |view| match view.resolve(name, &PersistentNameSelection::Exact).result {
                Ok(PersistentNameResolution::Exact(PersistentNameTarget::Entity {
                    entity,
                    ..
                })) => Some(entity),
                _ => None,
            },
        )
        .unwrap()
}

fn grouped(world: &World, basis: &AdmittedRelationalBranchBasis, key: &str) -> bool {
    let host = host();
    world
        .runtime
        .with_persistent_names_at_observation(
            &ExecutionRequest::serial(&host),
            &basis.observation(),
            |view| {
                view.group_of_member(GROUP_SCHEME, &World::authored_name(key))
                    .is_some()
            },
        )
        .unwrap()
}

fn names(world: &World, basis: &AdmittedRelationalBranchBasis, keys: &[&str]) -> Vec<bool> {
    keys.iter()
        .map(|key| live(world, basis, key).is_some())
        .collect()
}

/// `C1 = {a}`, `C2 = {b}`, `C3 = {c}` grouped with `a`; returns each head.
fn three_named_commits(world: &World) -> [AdmittedRelationalBranchBasis; 3] {
    world.authored(&world.main(), &["a".into()]);
    let c1 = world.main();
    world.authored(&world.main(), &["b".into()]);
    let c2 = world.main();
    world.authored(&world.main(), &["c".into()]);
    let (a, c) = (World::authored_name("a"), World::authored_name("c"));
    world.group(&world.main(), &[a, c], 2);
    [c1, c2, world.main()]
}

#[test]
fn undo_and_redo_show_exactly_each_heads_names_and_redo_restores_the_handles() {
    let world = World::new();
    let [c1, c2, c3] = three_named_commits(&world);
    let handles: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|key| live(&world, &c3, key))
        .collect();

    let undone = navigate(&world, &c3, &c1);
    assert_eq!(
        names(&world, &undone, &["a", "b", "c"]),
        [true, false, false]
    );
    assert!(!grouped(&world, &undone, "a"), "the undone group is gone");

    let one = navigate(&world, &undone, &c2);
    assert_eq!(names(&world, &one, &["a", "b", "c"]), [true, true, false]);
    let redone = navigate(&world, &one, &c3);
    let after: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|key| live(&world, &redone, key))
        .collect();
    assert_eq!(after, handles, "a redo restores the exact handles");
    assert!(grouped(&world, &redone, "a") && grouped(&world, &redone, "c"));
}

#[test]
fn a_commit_from_an_undone_head_builds_on_its_names_alone() {
    let world = World::new();
    let [_, c2, c3] = three_named_commits(&world);
    let undone_c = live(&world, &c3, "c").unwrap();
    let undone = navigate(&world, &c3, &c2);
    // The undone name is free again: authoring it mints a new record.
    world.authored(&undone, &["c".into(), "d".into()]);
    let head = world.main();
    assert_eq!(names(&world, &head, &["a", "b", "c", "d"]), [true; 4]);
    assert_ne!(live(&world, &head, "c"), Some(undone_c));
    assert!(
        !grouped(&world, &head, "a"),
        "no ghost group from the undone commit"
    );
    // Another commit keeps the undone run hidden.
    world.authored(&head, &["e".into()]);
    assert!(!grouped(&world, &world.main(), "a"));
}

#[test]
fn a_checkpoint_while_undone_reopens_at_the_head_and_later_writes_see_no_ghosts() {
    let world = World::durable();
    let [_, c2, c3] = three_named_commits(&world);
    let undone_c = live(&world, &c3, "c").unwrap();
    let undone = navigate(&world, &c3, &c2);
    drop((c2, c3));
    world.acknowledge_checkpoint();
    // Acknowledgement rebinds the captured lead and cuts the branch again.
    assert_eq!(
        names(&world, &world.main(), &["a", "b", "c"]),
        [true, true, false]
    );
    drop(undone);

    let world = world.reopened();
    let head = world.main();
    assert_eq!(names(&world, &head, &["a", "b", "c"]), [true, true, false]);
    assert!(!grouped(&world, &head, "a"));
    world.authored(&head, &["c".into()]);
    let written = world.main();
    assert_eq!(names(&world, &written, &["a", "b", "c"]), [true; 3]);
    assert_ne!(live(&world, &written, "c"), Some(undone_c));
    assert!(
        !grouped(&world, &written, "a"),
        "no ghost group after reopen"
    );

    // The write lands in the tail after the checkpoint captured mid-stack.
    let world = world.reopened();
    let head = world.main();
    assert_eq!(names(&world, &head, &["a", "b", "c"]), [true; 3]);
    assert_ne!(live(&world, &head, "c"), Some(undone_c));
    assert!(!grouped(&world, &head, "a"));
}

#[test]
fn a_redo_after_an_acknowledged_checkpoint_while_undone_restores_the_lead() {
    let world = World::durable();
    let [c1, _, c3] = three_named_commits(&world);
    let handles: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|key| live(&world, &c3, key))
        .collect();
    let undone = navigate(&world, &c3, &c1);
    world.acknowledge_checkpoint();
    let redone = navigate(&world, &undone, &c3);
    let after: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|key| live(&world, &redone, key))
        .collect();
    assert_eq!(after, handles);
    assert!(grouped(&world, &redone, "c"));
    // Authoring after the redo builds on the restored names.
    world.authored(&redone, &["d".into()]);
    assert_eq!(
        names(&world, &world.main(), &["a", "b", "c", "d"]),
        [true; 4]
    );
}

#[test]
fn recovery_without_a_checkpoint_rebuilds_the_navigated_names() {
    let world = World::durable();
    let [_, c2, c3] = three_named_commits(&world);
    let undone = navigate(&world, &c3, &c2);
    drop((c2, c3));
    let world = world.reopened();
    assert_eq!(
        names(&world, &world.main(), &["a", "b", "c"]),
        [true, true, false]
    );
    drop(undone);
    world.authored(&world.main(), &["d".into()]);
    let world = world.reopened();
    let head = world.main();
    assert_eq!(
        names(&world, &head, &["a", "b", "c", "d"]),
        [true, true, false, true]
    );
    assert!(!grouped(&world, &head, "a"));
}
