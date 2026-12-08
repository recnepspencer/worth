#![forbid(unsafe_code)]

use std::path::PathBuf;

use super::outputs::{birth, keys, read, sculpt, World};
use super::{
    authenticate_operator, request_scope, world, ModelFactsRow, WorthQueryPrincipalResolutionMode,
};
use sculpt::{Plan, Step};
use worth_query_host::facade::product::WorthQueryProductBranch;

const NAMED_MEMBER: &str = "retired-member";
const UNNAMED_MODEL: &str = "b";

#[test]
fn mixed_ordinary_deletions_replay_in_canonical_event_order() {
    let directory = Directory(world::home::location());
    let mut world = seeded(&directory);
    world.committed("ordinary-deletions", ordinary_deletions());
    assert_members_absent(&world);
    // Drop live custody with the edit in the journal tail. Cold open checks
    // independently replayed events, decisions and digest bases, including
    // the exact event IDs.
    world.crash_and_reopen();
    assert_members_absent(&world);
}

#[test]
fn cancelled_gesture_with_mixed_deletions_replays_on_directory_open() {
    let directory = Directory(world::home::location());
    let mut world = seeded(&directory);
    let home = world.host.home();
    let principal = authenticate_operator(home.runtime().installed_schema(), &request_scope());
    let session = home.session(&principal);
    let gesture = session.workspace().begin_gesture("Delete members").unwrap();
    let preview = gesture.select_workspace_target();
    let fork = preview.branch();
    let token = "preview-deletions";
    sculpt::author(token, ordinary_deletions());
    preview
        .run(sculpt::Intent {
            token: token.into(),
        })
        .unwrap();
    assert!(world::member_identity(&world.host, fork, NAMED_MEMBER).is_none());
    assert!(model_identity(&world, fork).is_none());
    assert!(world.live(NAMED_MEMBER));
    assert!(model_identity(&world, session.branch()).is_some());
    drop(preview);
    gesture
        .cancel()
        .unwrap_or_else(|cause| panic!("gesture cancel failed: {cause:?}"));
    assert!(session.workspace().unsettled_gestures().unwrap().is_empty());
    world.crash_and_reopen();
    assert!(world.live(NAMED_MEMBER));
    assert!(model_identity(&world, world.host.current_world()).is_some());
    assert!(!world.live("new-named"));
}

#[test]
fn an_explicit_retirement_before_plain_deletes_replays_in_canonical_event_order() {
    let directory = Directory(world::home::location());
    let mut world = seeded(&directory);
    let mut plan = ordinary_deletions();
    plan.reads = keys(&[NAMED_MEMBER]);
    plan.plain_reads.clear();
    plan.steps.insert(0, Step::Retire(read(NAMED_MEMBER)));
    world.committed("explicit-retirement", plan);
    assert_members_absent(&world);
    world.crash_and_reopen();
    assert_members_absent(&world);
}

fn ordinary_deletions() -> Plan {
    Plan {
        plain_reads: keys(&[NAMED_MEMBER]),
        delete_models: keys(&[UNNAMED_MODEL]),
        deletes: keys(&[NAMED_MEMBER]),
        creates: keys(&["new-named"]),
        steps: vec![Step::Birth(
            "new-named".into(),
            birth("retirement-edit", "authored"),
        )],
        ..Plan::default()
    }
}

fn seeded(directory: &Directory) -> World {
    let world = World::open_directory(directory.0.clone());
    world.committed(
        "seed-retirement-member",
        Plan {
            creates: keys(&[NAMED_MEMBER]),
            steps: vec![Step::Birth(
                NAMED_MEMBER.into(),
                birth("retirement-member", "authored"),
            )],
            ..Plan::default()
        },
    );
    let branch = world.host.current_world();
    let model = model_identity(&world, branch).expect("unnamed model");
    let member = world::member_identity(&world.host, branch, NAMED_MEMBER).expect("named member");
    assert!(model < member, "ordinary deletions run in record order");
    world.checkpoint();
    world
}

fn assert_members_absent(world: &World) {
    assert!(!world.live(NAMED_MEMBER));
    assert!(model_identity(world, world.host.current_world()).is_none());
    assert!(world.live("new-named"));
}

fn model_identity(world: &World, branch: WorthQueryProductBranch) -> Option<(u32, u64, u32)> {
    world
        .host
        .with_host_advancement(|phase| {
            let selected = world.host.on_branch(branch).select(&phase).unwrap();
            match selected.resolve_entity(
                &phase,
                ModelFactsRow::COL.modelkey,
                UNNAMED_MODEL.to_owned(),
                &request_scope(),
                WorthQueryPrincipalResolutionMode::Certification,
            ) {
                Ok(entity) => {
                    let id = entity.relational_record_identity_parts();
                    Some((id.partition_id(), id.local_slot(), id.generation()))
                }
                Err(denial)
                    if denial.kind()
                        == super::WorthQueryEntityResolutionDenialKind::Refused(
                            super::WorthQueryEntityResolutionRefusalKind::UnknownEntity,
                        ) =>
                {
                    None
                }
                Err(denial) => panic!("could not resolve model: {denial:?}"),
            }
        })
        .unwrap()
}

struct Directory(PathBuf);

impl Drop for Directory {
    fn drop(&mut self) {
        if self.0.is_dir() {
            std::fs::remove_dir_all(&self.0).expect("remove retirement replay fixture");
        }
    }
}
