//! A key names a row whether or not its writer may see it, so an insert
//! never tells a writer more than a read would: a writer who may not
//! write the scope is refused alike whether the key is taken, and one who
//! writes it unseen is told the key's row is not found, as a row never
//! inserted would be told nowhere else.

use worth_query_decl::{Ability, EntityRef};
use worth_query_host::{Acted, GrantTarget, Run, SnapshotRead, MAIN};

use super::super::fixture::{
    editor_home, grant, principal, text, DriveEdit, DriveOp, DriveOps, InsertPartKeyed, Part,
    TextKey, EDITED_ELSEWHERE, EDITOR, SCOPE,
};
use super::super::posture_isolation::drive;

fn insert_keyed(
    session: &worth_query_host::Session<super::super::fixture::Cad>,
    input: InsertPartKeyed,
) -> Result<EntityRef<Part>, worth_query_host::Error> {
    session
        .act(Run::fresh(input))
        .and_then(Acted::executed)
        .map(|(row, _)| row)
}

#[test]
fn a_key_taken_out_of_its_writers_sight_refuses_as_not_found() {
    let (home, editor) = editor_home();
    let [hidden, _] = EDITED_ELSEWHERE;
    let drop = principal(&home, "drop", EDITOR);
    grant(
        &home,
        ("drop@1", drop),
        &[Ability::Write],
        GrantTarget::Scope(hidden),
    );
    let drop = home.session(drop).unwrap();
    insert_keyed(
        &editor,
        InsertPartKeyed {
            scope: Some(hidden.get()),
            key: text("secret"),
            name: text("secret"),
            x: 1,
            y: 0,
            pause: false,
        },
    )
    .unwrap();
    let head = editor.pin().unwrap().commit();
    let secret = EntityRef::<Part>::keyed(hidden, &TextKey::new("secret")).unwrap();
    let refused = insert_keyed(
        &drop,
        InsertPartKeyed {
            scope: Some(hidden.get()),
            key: text("secret"),
            name: text("mine"),
            x: 2,
            y: 0,
            pause: false,
        },
    );
    assert!(
        matches!(refused, Err(ref __e) if __e.not_found() == Some(secret.id())),
        "{refused:?}"
    );
    assert_eq!(
        editor.pin().unwrap().commit(),
        head,
        "the hidden row is untouched"
    );
    assert_eq!(editor.pin().unwrap().view(secret).unwrap().x, 1);
    let fresh = insert_keyed(
        &drop,
        InsertPartKeyed {
            scope: Some(hidden.get()),
            key: text("fresh"),
            name: text("fresh"),
            x: 3,
            y: 0,
            pause: false,
        },
    );
    assert_eq!(
        fresh.unwrap(),
        EntityRef::keyed(hidden, &TextKey::new("fresh")).unwrap()
    );
}

#[test]
fn a_writer_outside_a_scope_is_refused_alike_whether_its_key_is_taken() {
    let refusal = |taken: bool| {
        let (home, editor) = editor_home();
        let [elsewhere, _] = EDITED_ELSEWHERE;
        if taken {
            insert_keyed(
                &editor,
                InsertPartKeyed {
                    scope: Some(elsewhere.get()),
                    key: text("secret"),
                    name: text("s"),
                    x: 1,
                    y: 0,
                    pause: false,
                },
            )
            .unwrap();
        }
        let head = editor.pin().unwrap().commit();
        let outsider = home.session(principal(&home, "outsider", EDITOR)).unwrap();
        let refused = insert_keyed(
            &outsider,
            InsertPartKeyed {
                scope: Some(elsewhere.get()),
                key: text("secret"),
                name: text("mine"),
                x: 2,
                y: 0,
                pause: false,
            },
        );
        assert_eq!(editor.pin().unwrap().commit(), head);
        format!("{:?}", refused.unwrap_err())
    };
    assert_eq!(refusal(true), refusal(false));
}

#[test]
fn a_writer_reaching_a_scope_only_through_a_folder_is_refused_alike_whether_its_key_is_filed_there()
{
    // The outsider writes what the folder files and holds no right on the
    // scope itself: a hidden doc filed in the folder must not admit it.
    let refusal = |taken: bool| {
        let (home, editor, _, (folder, _, _)) = drive();
        let outsider = home
            .govern(|tx| tx.set_principal(b"outsider", true))
            .unwrap()
            .0;
        let on_folder = GrantTarget::Entity(folder.id());
        grant(
            &home,
            ("outsider folder", outsider),
            &[Ability::Write],
            on_folder,
        );
        grant(
            &home,
            ("outsider main", outsider),
            &[Ability::Write],
            GrantTarget::Branch(MAIN),
        );
        let file = |session: &worth_query_host::Session<_>, size| {
            session
                .act(Run::fresh(DriveEdit {
                    batch: DriveOps {
                        ops: vec![DriveOp::InsertFiledDocKeyed {
                            scope: None,
                            folder,
                            key: text("secret"),
                            size,
                        }],
                    },
                }))
                .and_then(Acted::executed)
                .map(|(res, _)| res.docs[0])
        };
        if taken {
            assert_eq!(
                file(&editor, 1).unwrap(),
                EntityRef::keyed(SCOPE, &TextKey::new("secret")).unwrap()
            );
        }
        let head = editor.pin().unwrap().commit();
        let refused = file(&home.session(outsider).unwrap(), 2);
        assert_eq!(editor.pin().unwrap().commit(), head);
        format!("{:?}", refused.unwrap_err())
    };
    let free = refusal(false);
    assert!(free.contains("RowsOutOfReach"), "{free}");
    assert_eq!(refusal(true), free);
}
