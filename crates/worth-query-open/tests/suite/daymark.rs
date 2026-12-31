//! A task's identity and fields survive a change of disclosure scope.

use super::fixture::{config, entrant, grant, principal, text, EDITOR, SCOPE, VIEWER};
use worth_query_decl::lowering::WorthEntity as _;
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    ScopeKey, WorthEntity,
};
use worth_query_host::{
    Acted, ChangeKind, ConflictReview, Error, GrantTarget, Home, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsConflictReviewExt;
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "daymark.task")]
pub struct Task {
    pub title: BoundedString<32>,
}

#[worth_query_host::action(name = "daymark.move_task", writes(Task))]
pub fn move_task(
    w: &mut worth_query_host::Draft<'_, Daymark, MoveTask>,
    task: EntityRef<Task>,
    dest: u64,
    rewrite: bool,
) -> Result<(), Error> {
    if rewrite {
        w.set(task, Task::TITLE, text("published"))?;
    }
    w.move_scope(task, ScopeKey::__from_raw_storage(dest))
}

#[worth_query_host::action(name = "daymark.move_task_scope", writes(Task))]
pub fn move_task_scope(
    d: &mut worth_query_host::Draft<'_, Daymark, MoveTaskScope>,
    row: worth_query_decl::EntityRef<Task>,
    scope: u64,
) -> Result<(), worth_query_host::Error> {
    d.move_scope(row, worth_query_decl::ScopeKey::__from_raw_storage(scope))
}

#[worth_query_host::action(name = "daymark.insert_task", writes(Task))]
pub fn insert_task(
    d: &mut worth_query_host::Draft<'_, Daymark, InsertTask>,
    scope: Option<u64>,
    title: BoundedString<32>,
) -> Result<worth_query_decl::EntityRef<Task>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Task { title }),
        None => d.insert(Task { title }),
    }
}

#[worth_query_host::action(name = "daymark.set_task_title", writes(Task::TITLE))]
pub fn set_task_title(
    d: &mut worth_query_host::Draft<'_, Daymark, SetTaskTitle>,
    row: worth_query_decl::EntityRef<Task>,
    value: BoundedString<32>,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Task::TITLE, value)
}

worth_program! {
    pub struct Daymark;
    name: "daymark",


    declare: [Task, MoveTask, MoveTaskScope, InsertTask, SetTaskTitle],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const DEST: ScopeKey = ScopeKey::__from_raw_storage(9);

fn relocate(session: &Session<Daymark>, row: EntityRef<Task>) -> Result<(), Error> {
    session
        .act(Run::fresh(MoveTaskScope {
            row,
            scope: (DEST).get(),
        }))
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
        .act(Run::fresh(InsertTask {
            scope: None,
            title: text("inventory"),
        }))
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

fn make_task(editor: &Session<Daymark>, title: &str) -> EntityRef<Task> {
    editor
        .act(Run::fresh(InsertTask {
            scope: None,
            title: text(title),
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn preview_move(
    dest: ScopeKey,
    original: &str,
    rewrite: bool,
    diverge: bool,
) -> [(
    worth_query_host::PinnedSnapshot<Daymark>,
    ConflictReview<Daymark>,
    EntityRef<Task>,
); 3] {
    let (home, editor, reviewers) = review_world(dest);
    let task = make_task(&editor, original);
    let source = editor.branches().create("move").unwrap();
    if diverge {
        make_task(&editor, "unrelated");
    }
    editor.branches().switch(source).unwrap();
    editor
        .act(Run::fresh(MoveTask {
            task,
            dest: dest.get(),
            rewrite,
        }))
        .unwrap()
        .executed()
        .unwrap();
    reviewers.map(|who| {
        let s = home.session(who).unwrap();
        let base = s.pin().unwrap();
        let review = s
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        assert_eq!(review.fast_forward(), !diverge);
        (base, review, task)
    })
}

#[test]
fn a_move_preview_discloses_each_placement_once_and_keeps_hidden_titles_indistinguishable() {
    use worth_query_ops::OpsReadExt;
    for dest in [DEST, SAME_CLUSTER] {
        for diverge in [false, true] {
            let [enter, leave, both] = preview_move(dest, "private", true, diverge);
            let [twin, ..] = preview_move(dest, "different", true, diverge);
            let enter_diff = enter.1.with_candidate(|p| p.diff_from(&enter.0)).unwrap();
            let twin_diff = twin.1.with_candidate(|p| p.diff_from(&twin.0)).unwrap();
            assert_eq!(enter_diff, twin_diff);
            let enter_title = enter
                .1
                .with_candidate(|p| p.field(enter.2, Task::TITLE))
                .unwrap();
            let twin_title = twin
                .1
                .with_candidate(|p| p.field(twin.2, Task::TITLE))
                .unwrap();
            assert_eq!(enter_title, twin_title);
            for ((base, review, task), expected) in [
                (enter, ChangeKind::Inserted),
                (leave, ChangeKind::Removed),
                (
                    both,
                    ChangeKind::Updated {
                        fields: vec![Task::TITLE.id()],
                    },
                ),
            ] {
                let changes: Vec<_> = review
                    .with_candidate(|p| p.diff_from(&base))
                    .unwrap()
                    .into_iter()
                    .filter(|c| c.entity.table() == Task::ENTITY.table())
                    .collect();
                assert_eq!(changes.len(), 1);
                assert_eq!(changes[0].kind, expected);
                let before_title = base.get_view(task).unwrap().map(|v| v.title);
                let after_title = review
                    .with_candidate(|p| p.get_view(task))
                    .unwrap()
                    .map(|v| v.title);
                assert_eq!(
                    before_title,
                    (expected != ChangeKind::Inserted).then(|| text("private"))
                );
                assert_eq!(
                    after_title,
                    (expected != ChangeKind::Removed).then(|| text("published"))
                );
            }
        }
    }
}

#[test]
fn a_move_without_edits_reports_only_visibility_changes_in_the_preview() {
    use worth_query_ops::OpsReadExt;
    for dest in [SAME_CLUSTER, DEST] {
        for diverge in [false, true] {
            let [enter, leave, both] = preview_move(dest, "unchanged", false, diverge);
            for ((base, view, _), expected) in
                [(enter, ChangeKind::Inserted), (leave, ChangeKind::Removed)]
            {
                let changes: Vec<_> = view
                    .with_candidate(|p| p.diff_from(&base))
                    .unwrap()
                    .into_iter()
                    .filter(|c| c.entity.table() == Task::ENTITY.table())
                    .collect();
                assert_eq!(changes.len(), 1);
                assert_eq!(changes[0].kind, expected);
            }
            let both_changes = both.1.with_candidate(|p| p.diff_from(&both.0)).unwrap();
            assert!(both_changes.is_empty(), "{both_changes:?}");
        }
    }
}

#[test]
fn a_source_field_hidden_on_its_branch_stays_hidden_when_the_target_moved() {
    use worth_query_ops::OpsReadExt;
    let (home, editor, [reviewer, _, _]) = review_world(SAME_CLUSTER);
    let task = make_task(&editor, "initial");
    let source = editor.branches().create("edit").unwrap();
    editor
        .act(Run::fresh(MoveTaskScope {
            row: task,
            scope: (SAME_CLUSTER).get(),
        }))
        .unwrap()
        .executed()
        .unwrap();
    editor.branches().switch(source).unwrap();
    editor
        .act(Run::fresh(SetTaskTitle {
            row: task,
            value: text("revised"),
        }))
        .unwrap()
        .executed()
        .unwrap();
    let s = home.session(reviewer).unwrap();
    let base = s.pin().unwrap();
    let review = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert_eq!(base.view(task).unwrap().title, text("initial"));
    let changes = review.with_candidate(|p| p.diff_from(&base)).unwrap();
    assert_eq!(changes.len(), 1);
    let after = review.with_candidate(|p| p.view(task)).unwrap().title;
    assert_eq!(after, text("revised"));
}
