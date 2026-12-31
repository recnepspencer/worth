//! A task's identity and fields survive a change of disclosure scope.

use super::fixture::{config, entrant, grant, principal, text, EDITOR, SCOPE, VIEWER};
use worth_query_decl::{
    lowering::DisclosedField, worth_program, Ability, BoundedString, BranchAuthorization, EntityId,
    EntityRef, RebacPolicy, ScopeKey, Value, WorthAction, WorthEntity,
};
use worth_query_host::{
    Acted, ChangeKind, Error, GrantTarget, Home, MergeReview, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "daymark.task")]
pub struct Task {
    pub title: BoundedString<32>,
}

#[derive(WorthAction)]
#[worth(name = "daymark.move_task", writes(Task))]
pub struct MoveTask {}

worth_program! {
    pub struct Daymark;
    name: "daymark",
    entities: [Task],
    actions: [MoveTask],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const DEST: ScopeKey = ScopeKey::__from_raw_storage(9);

fn relocate(session: &Session<Daymark>, row: EntityRef<Task>) -> Result<(), Error> {
    session
        .act(Run::fresh(session.principal(), MoveTask {}), |w, _| {
            w.move_scope(row, DEST)
        })
        .and_then(Acted::executed)
        .map(drop)
}

#[test]
fn moving_a_task_requires_both_write_grants_and_never_distinguishes_hidden_from_absent() {
    let home =
        worth_query_open::HomeBuilder::<Daymark>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let writer = principal(&home, "writer", EDITOR);
    let editor = home.session(writer).unwrap();
    let reader = principal(&home, "reader", VIEWER);
    grant(
        &home,
        ("commit", reader),
        &[Ability::Write],
        GrantTarget::Branch(MAIN),
    );
    grant(
        &home,
        ("destination", reader),
        EDITOR,
        GrantTarget::Scope(DEST),
    );
    let destination = home.session(reader).unwrap();
    let (row, _) = editor
        .act(Run::fresh(writer, MoveTask {}), |w, _| {
            w.insert(Task {
                title: text("inventory"),
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    for session in [&editor, &destination] {
        assert!(
            matches!(relocate(session, row), Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized)
        );
        let pin = session.pin().unwrap();
        assert_eq!(pin.partition::<Task>(SCOPE).unwrap().len(), 1);
        assert!(pin.partition::<Task>(DEST).unwrap().is_empty());
    }
    let hidden = home.session(entrant(&home, "hidden")).unwrap();
    let absent = EntityRef::new(worth_query_decl::EntityId::new(row.id().table(), 77, 0)).unwrap();
    for id in [row, absent] {
        assert!(matches!(relocate(&hidden, id), Err(ref __e) if __e.not_found() == Some(id.id())));
    }
    grant(
        &home,
        ("transfer", writer),
        EDITOR,
        GrantTarget::Scope(DEST),
    );
    relocate(&editor, row).unwrap();
    let pin = destination.pin().unwrap();
    assert!(pin.partition::<Task>(SCOPE).unwrap().is_empty());
    assert_eq!(pin.partition::<Task>(DEST).unwrap().len(), 1);
    assert_eq!(pin.view(row).unwrap().title.as_str(), "inventory");
}

const SAME_CLUSTER: ScopeKey = ScopeKey::__from_raw_storage(u64::MAX - 64);

fn review_world(dest: ScopeKey) -> (Home<Daymark>, Session<Daymark>, [EntityId; 3]) {
    use super::fixture::OWNER;

    let home =
        worth_query_open::HomeBuilder::<Daymark>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let writer = principal(&home, "writer", OWNER);
    let editor = home.session(writer).unwrap();
    grant(&home, ("move", writer), EDITOR, GrantTarget::Scope(dest));
    let old = principal(&home, "old", VIEWER);
    let new = entrant(&home, "new");
    grant(&home, ("read", new), VIEWER, GrantTarget::Scope(dest));
    for (label, who) in [("review-old", old), ("review-new", new)] {
        grant(
            &home,
            (label, who),
            &[Ability::Merge],
            GrantTarget::Branch(MAIN),
        );
    }
    (home, editor, [new, old, writer])
}

fn insert_task(editor: &Session<Daymark>, title: &str) -> EntityRef<Task> {
    editor
        .act(Run::fresh(editor.principal(), MoveTask {}), |w, _| {
            w.insert(Task { title: text(title) })
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn preview_move(
    dest: ScopeKey,
    original: &str,
    rewrite: bool,
    diverge: bool,
) -> [MergeReview<Daymark>; 3] {
    let (home, editor, reviewers) = review_world(dest);
    let writer = editor.principal();
    let task = insert_task(&editor, original);
    let source = editor.branches().create("move").unwrap();
    if diverge {
        insert_task(&editor, "unrelated");
    }
    editor.branches().switch(source).unwrap();
    editor
        .act(Run::fresh(writer, MoveTask {}), |w, _| {
            if rewrite {
                w.set(task, Task::TITLE, text("published"))?;
            }
            w.move_scope(task, dest)
        })
        .unwrap()
        .executed()
        .unwrap();
    reviewers.map(|who| {
        let review = home
            .session(who)
            .unwrap()
            .branches()
            .review(source)
            .unwrap();
        assert_eq!(review.fast_forward(), !diverge);
        review
    })
}

#[test]
fn a_move_preview_discloses_each_placement_once_and_keeps_hidden_titles_indistinguishable() {
    for dest in [DEST, SAME_CLUSTER] {
        for diverge in [false, true] {
            let [enter, leave, both] = preview_move(dest, "private", true, diverge);
            let [twin, ..] = preview_move(dest, "different", true, diverge);
            assert_eq!(enter.landed_values(), twin.landed_values());
            assert_eq!(enter.landed(), twin.landed());
            for (review, expected) in [
                (enter, ChangeKind::Inserted),
                (leave, ChangeKind::Removed),
                (
                    both,
                    ChangeKind::Updated {
                        fields: vec![Task::TITLE.id()],
                    },
                ),
            ] {
                let changes = review.landed_of::<Task>().unwrap();
                assert_eq!(changes.len(), 1);
                assert_eq!(changes[0].kind, expected);
                let values = review.landed_values().unwrap();
                assert_eq!(values.len(), 1);
                let title = &values[0];
                assert_eq!(title.field, "title");
                assert_eq!(
                    title.before,
                    (expected != ChangeKind::Inserted)
                        .then(|| DisclosedField::Value(Value::text("private")))
                );
                assert_eq!(
                    title.after,
                    (expected != ChangeKind::Removed)
                        .then(|| DisclosedField::Value(Value::text("published")))
                );
                assert_eq!(title.source, title.after);
            }
        }
    }
}

#[test]
fn a_move_without_edits_reports_only_visibility_changes_in_the_preview() {
    for dest in [SAME_CLUSTER, DEST] {
        for diverge in [false, true] {
            let [enter, leave, both] = preview_move(dest, "unchanged", false, diverge);
            for (view, expected) in [(enter, ChangeKind::Inserted), (leave, ChangeKind::Removed)] {
                let changes = view.landed_of::<Task>().unwrap();
                assert_eq!(changes.len(), 1);
                assert_eq!(changes[0].kind, expected);
            }
            assert!(both.landed().unwrap().is_empty(), "{both:?}");
            assert!(both.landed_values().unwrap().is_empty(), "{both:?}");
        }
    }
}

#[test]
fn a_source_field_hidden_on_its_branch_stays_hidden_when_the_target_moved() {
    let (home, editor, [reviewer, _, _]) = review_world(SAME_CLUSTER);
    let task = insert_task(&editor, "initial");
    let source = editor.branches().create("edit").unwrap();
    editor
        .act(Run::fresh(task, MoveTask {}), |w, _| {
            w.move_scope(task, SAME_CLUSTER)
        })
        .unwrap()
        .executed()
        .unwrap();
    editor.branches().switch(source).unwrap();
    editor
        .act(Run::fresh(task, MoveTask {}), |w, _| {
            w.set(task, Task::TITLE, text("revised"))
        })
        .unwrap()
        .executed()
        .unwrap();
    let review = home
        .session(reviewer)
        .unwrap()
        .branches()
        .review(source)
        .unwrap();
    let values = review.landed_values().unwrap();
    assert_eq!(values.len(), 1);
    let title = &values[0];
    assert_eq!(
        title.before,
        Some(DisclosedField::Value(Value::text("initial")))
    );
    assert_eq!(title.source, None);
    assert_eq!(
        title.after,
        Some(DisclosedField::Value(Value::text("revised")))
    );
}
