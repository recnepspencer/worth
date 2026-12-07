//! Persistent names and groups follow a branch head that navigates back and
//! forth among its own retained commits: an undone commit's names are gone,
//! a redo restores the exact handles, a commit authored from an undone head
//! never sees the undone names, and a checkpoint captured while undone
//! reopens with the head's names and keeps the undone ones for a redo.
use crate::cost::relational::composed_world::World;
use worth_execution::{CancellationToken, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_relational::facade::branch::{
    AdmittedRelationalBranchBasis, RelationalBranchNavigationDenial, RelationalBranchTransitionStop,
};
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

#[test]
fn an_earlier_fork_commit_replaces_a_later_redo_tip() {
    select_earlier_fork_commit(false);
}

#[test]
fn an_earlier_fork_commit_replaces_a_later_redo_tip_after_checkpoint() {
    select_earlier_fork_commit(true);
}

fn select_earlier_fork_commit(checkpoint_while_undone: bool) {
    let world = World::durable();
    world.authored(&world.main(), &["base".into()]);
    let base = world.main();
    let side = world.fork("side");
    world.authored(&side, &["incoming".into()]);
    let incoming = live(&world, &world.branch("side"), "incoming");
    world.authored(&world.main(), &["abandoned".into()]);
    let abandoned = world.main();
    let former_holder = live(&world, &abandoned, "abandoned").unwrap();
    assert!(world.branch("side").observation().commit_id() < abandoned.observation().commit_id());
    navigate(&world, &abandoned, &base);
    let world = if checkpoint_while_undone {
        world.acknowledge_checkpoint();
        world.reopened()
    } else {
        world
    };
    let selected = navigate(&world, &world.main(), &world.branch("side"));
    assert_eq!(live(&world, &selected, "incoming"), incoming);
    assert!(incoming.is_some());
    assert_eq!(live(&world, &selected, "abandoned"), None);
    world.authored(&selected, &["abandoned".into()]);

    let world = world.reopened();
    assert_eq!(live(&world, &world.main(), "incoming"), incoming);
    assert_eq!(
        names(&world, &world.main(), &["base", "abandoned"]),
        [true; 2]
    );
    assert_eq!(live(&world, &world.branch("side"), "abandoned"), None);
    assert_ne!(
        live(&world, &world.main(), "abandoned"),
        Some(former_holder)
    );
}

#[test]
fn a_retained_commit_from_a_deleted_branch_cannot_replace_naming() {
    let world = World::new();
    world.authored(&world.main(), &["base".into()]);
    let main = world.main();
    let base = live(&world, &main, "base");
    let side = world.fork("side");
    world.authored(&side, &["incoming".into()]);
    let selected = world.branch("side");
    let host = host();
    let execution = ExecutionRequest::serial(&host);
    let services = world.runtime.owner_component_services();
    let lifecycle = services.lifecycle_port();
    lifecycle
        .delete_branch(&execution, selected.identity())
        .unwrap();
    assert!(world
        .runtime
        .branch_identity(selected.identity().branch_id())
        .is_err());

    assert_naming_navigation_refused(&world, &main, &selected);
    let unchanged = world.main();
    assert_eq!(unchanged.reference(), main.reference());
    assert_eq!(live(&world, &unchanged, "base"), base);
    assert!(base.is_some());
}

#[test]
fn an_earlier_live_fork_commit_cannot_be_selected_as_undo() {
    refuse_earlier_fork_commit(false);
}

#[test]
fn an_earlier_deleted_fork_commit_cannot_be_selected_as_undo() {
    refuse_earlier_fork_commit(true);
}

fn refuse_earlier_fork_commit(delete_source: bool) {
    let world = World::new();
    world.authored(&world.main(), &["base".into()]);
    let side = world.fork("side");
    world.authored(&side, &["incoming".into()]);
    let earlier = world.branch("side");
    world.authored(&world.main(), &["main-only".into()]);
    let main = world.main();
    assert!(earlier.observation().commit_id() < main.observation().commit_id());
    if delete_source {
        let host = host();
        world
            .runtime
            .owner_component_services()
            .lifecycle_port()
            .delete_branch(&ExecutionRequest::serial(&host), earlier.identity())
            .unwrap();
        assert!(world
            .runtime
            .branch_identity(earlier.identity().branch_id())
            .is_err());
    }

    assert_naming_navigation_refused(&world, &main, &earlier);
    assert_eq!(
        names(&world, &world.main(), &["base", "main-only", "incoming"]),
        [true, true, false]
    );
}

#[test]
fn selecting_a_fork_commit_cannot_redo_the_abandoned_main_commit() {
    let world = World::new();
    world.authored(&world.main(), &["base".into()]);
    let base = world.main();
    let side = world.fork("side");
    world.authored(&side, &["incoming".into()]);
    let incoming = world.branch("side");
    world.authored(&world.main(), &["abandoned".into()]);
    let abandoned = world.main();
    let undone = navigate(&world, &abandoned, &base);
    let selected = navigate(&world, &undone, &incoming);
    assert!(selected.observation().commit_id() < abandoned.observation().commit_id());

    assert_naming_navigation_refused(&world, &selected, &abandoned);
    assert_eq!(
        names(&world, &world.main(), &["base", "incoming", "abandoned"]),
        [true, true, false]
    );
}

fn assert_naming_navigation_refused(
    world: &World,
    expected: &AdmittedRelationalBranchBasis,
    target: &AdmittedRelationalBranchBasis,
) {
    let host = host();
    let moved = world
        .runtime
        .owner_component_services()
        .lifecycle_port()
        .navigate_branch(&ExecutionRequest::serial(&host), expected, target);
    assert!(matches!(
        moved,
        Err(RelationalBranchTransitionStop::Denied(
            RelationalBranchNavigationDenial::NamingUnavailable
        ))
    ));
    assert_eq!(world.main().reference(), expected.reference());
}
