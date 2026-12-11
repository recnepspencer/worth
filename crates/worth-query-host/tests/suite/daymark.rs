//! A task's identity and fields survive a change of disclosure scope.

use super::fixture::{config, entrant, grant, principal, text, EDITOR, SCOPE, VIEWER};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAction,
    WorthSchema,
};
use worth_query_host::{
    Ability, Acted, Error, GrantTarget, Home, RamDisk, RamMedia, Run, ScopeKey, Session, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "daymark.task")]
pub struct Task {
    pub title: BoundedString<32>,
}

#[derive(WorthAction)]
#[worth(action = "daymark.move_task", writes(Task))]
pub struct MoveTask {}

worth_program! {
    pub struct Daymark;
    name: "daymark",
    entities: [Task],
    actions: [MoveTask],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const DEST: ScopeKey = ScopeKey::new(9);

fn relocate(session: &Session<Daymark>, row: EntityRef<Task>) -> Result<(), Error> {
    session
        .act::<MoveTask, _>(Run::Fresh, session.principal(), None, |w| {
            w.move_scope(row, DEST)
        })
        .and_then(Acted::executed)
        .map(drop)
}

#[test]
fn moving_a_task_requires_both_write_grants_and_never_distinguishes_hidden_from_absent() {
    let home = Home::<Daymark>::open(RamMedia::new(&RamDisk::new()), config())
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
        .act::<MoveTask, _>(Run::Fresh, writer, None, |w| {
            w.insert(Task {
                title: text("inventory"),
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    for session in [&editor, &destination] {
        assert!(matches!(relocate(session, row), Err(Error::Authz(_))));
        let pin = session.pin().unwrap();
        assert_eq!(pin.partition::<Task>(SCOPE).unwrap().len(), 1);
        assert!(pin.partition::<Task>(DEST).unwrap().is_empty());
    }
    let hidden = home.session(entrant(&home, "hidden")).unwrap();
    let absent = EntityRef::new(worth_query_host::EntityId::new(row.id().table(), 77, 0)).unwrap();
    for id in [row, absent] {
        assert!(matches!(relocate(&hidden, id), Err(Error::NotFound(key)) if key == id.id()));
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
    assert_eq!(pin.row(row).unwrap().title.as_str(), "inventory");
}
