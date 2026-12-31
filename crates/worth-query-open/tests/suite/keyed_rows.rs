//! A row inserted under a caller key has the identity its table, scope and
//! key derive: a reader reaches it by its key without a lookup, a second
//! insert of the key refuses instead of overwriting, and writers racing
//! for one key land one row.

mod disclosure;
mod lifecycle;

use worth_query_decl::{EntityRef, InlineBytes, ScopeKey};
use worth_query_host::{Acted, Error, Run, Session, SnapshotRead};
use worth_relational::Error as Rel;
use worth_value::GraphBreach;

use super::fixture::{
    config, editor_home, open_on_with_hooks, principal, text, Cad, CadHooks, CadOp, CadOps,
    CadResult, EditCad, InsertPartKeyed, OrderedKeyedParts, Part, PartsAtX, TextKey,
    EDITED_ELSEWHERE, EDITOR, SCOPE,
};

/// Runs `ops` as one committed edit of `session`'s principal.
pub(super) fn edit(session: &Session<Cad>, ops: Vec<CadOp>) -> Result<CadResult, Error> {
    session
        .act(Run::fresh(EditCad {
            batch: CadOps { ops },
        }))
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

pub(super) fn key_of(s: &str) -> TextKey {
    TextKey::new(s)
}

/// `write` refused because the key it inserts names `entity` already, a
/// row its writer sees.
pub(super) fn taken<R: std::fmt::Debug>(write: Result<R, Error>, entity: EntityRef<Part>) {
    assert!(
        matches!(write.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Relational(error))
            if matches!(**error, Rel::Law { law: GraphBreach::Uniqueness, entity: id } if id == entity.id())),
        "{write:?}"
    );
}

#[test]
fn a_keyed_row_is_the_one_its_key_names_and_readers_reach_it_by_key() {
    let (_home, editor) = editor_home();
    let bolt = edit(
        &editor,
        vec![CadOp::InsertPartKeyed {
            scope: None,
            key: text("bolt"),
            name: text("bolt"),
            x: 7,
            y: 1,
            cost: None,
        }],
    )
    .unwrap()
    .parts[0];
    assert_eq!(
        bolt,
        EntityRef::<Part>::keyed(SCOPE, &key_of("bolt")).unwrap()
    );
    let pin = editor.pin().unwrap();
    assert_eq!(
        pin.view(EntityRef::<Part>::keyed(SCOPE, &key_of("bolt")).unwrap())
            .unwrap()
            .x,
        7
    );
    assert_eq!(pin.query(PartsAtX { x: 7 }).unwrap().rows().len(), 1);
    let never = EntityRef::<Part>::keyed(SCOPE, &key_of("nut")).unwrap();
    assert!(matches!(pin.view(never), Err(ref __e) if __e.not_found() == Some(never.id())));
}

#[test]
fn one_key_names_another_row_in_each_scope_and_each_key_another_row() {
    let (_home, editor) = editor_home();
    let [one, two] = EDITED_ELSEWHERE;
    let rows = edit(
        &editor,
        vec![
            CadOp::InsertPartKeyed {
                scope: Some(one.get()),
                key: text("bolt"),
                name: text("bolt"),
                x: 1,
                y: 0,
                cost: None,
            },
            CadOp::InsertPartKeyed {
                scope: Some(two.get()),
                key: text("bolt"),
                name: text("bolt"),
                x: 2,
                y: 0,
                cost: None,
            },
            CadOp::InsertPartKeyed {
                scope: Some(one.get()),
                key: text("bolt2"),
                name: text("bolt2"),
                x: 3,
                y: 0,
                cost: None,
            },
        ],
    )
    .unwrap()
    .parts;
    let keys: [(ScopeKey, &str); 3] = [(one, "bolt"), (two, "bolt"), (one, "bolt2")];
    let pin = editor.pin().unwrap();
    for ((row, (scope, key)), x) in rows.iter().zip(keys).zip(1..) {
        assert_eq!(*row, EntityRef::keyed(scope, &key_of(key)).unwrap());
        assert_eq!(pin.view(*row).unwrap().x, x);
    }
    assert!(rows[0] != rows[1] && rows[0] != rows[2] && rows[1] != rows[2]);
}

#[test]
fn a_taken_key_refuses_a_second_insert_and_keeps_its_row() {
    let (_home, editor) = editor_home();
    let bolt = edit(
        &editor,
        vec![CadOp::InsertPartKeyed {
            scope: None,
            key: text("bolt"),
            name: text("bolt"),
            x: 1,
            y: 0,
            cost: None,
        }],
    )
    .unwrap()
    .parts[0];
    let head = editor.pin().unwrap().commit();
    taken(
        edit(
            &editor,
            vec![CadOp::InsertPartKeyed {
                scope: None,
                key: text("bolt"),
                name: text("bolt"),
                x: 2,
                y: 0,
                cost: None,
            }],
        ),
        bolt,
    );
    // The attempt's own insert takes the key for the rest of the attempt.
    let twice = edit(
        &editor,
        vec![
            CadOp::InsertPartKeyed {
                scope: None,
                key: text("nut"),
                name: text("nut"),
                x: 3,
                y: 0,
                cost: None,
            },
            CadOp::InsertPartKeyed {
                scope: None,
                key: text("nut"),
                name: text("nut"),
                x: 4,
                y: 0,
                cost: None,
            },
        ],
    );
    taken(twice, EntityRef::keyed(SCOPE, &key_of("nut")).unwrap());
    let pin = editor.pin().unwrap();
    assert_eq!(pin.commit(), head, "a refused insert commits nothing");
    assert_eq!(pin.view(bolt).unwrap().x, 1);
}

#[test]
fn an_ordered_stage_inserts_by_key_as_its_draft_does() {
    let (_home, editor) = editor_home();
    let (rows, _) = editor
        .act(Run::fresh(OrderedKeyedParts {
            xs: InlineBytes::new([1, 2]).unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        rows,
        ["bolt1", "bolt2"].map(|key| EntityRef::keyed(SCOPE, &key_of(key)).unwrap())
    );
    assert_eq!(editor.pin().unwrap().view(rows[1]).unwrap().x, 2);
}

#[test]
fn writers_racing_for_one_key_land_one_row() {
    let hooks = CadHooks::default();
    let disk = worth_query_open::RamDisk::new();
    let home = open_on_with_hooks(
        worth_query_open::RamMedia::new(&disk),
        config(),
        hooks.clone(),
    );
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let rival = home.session(principal(&home, "rival", EDITOR)).unwrap();
    let race = |session: &Session<Cad>, x: i64| {
        session
            .act(Run::fresh(InsertPartKeyed {
                scope: None,
                key: text("bolt"),
                name: text("bolt"),
                x,
                y: 0,
                pause: true,
            }))
            .and_then(Acted::executed)
            .map(|(row, _)| row)
    };
    let results = std::thread::scope(|scope| {
        let other = scope.spawn(|| race(&rival, 2));
        hooks.key_race_pause.wait_until_paused();
        let first = scope.spawn(|| race(&editor, 1));
        hooks.key_race_pause.release();
        [first.join().unwrap(), other.join().unwrap()]
    });
    let bolt = EntityRef::<Part>::keyed(SCOPE, &key_of("bolt")).unwrap();
    let landed: Vec<_> = results.iter().filter(|result| result.is_ok()).collect();
    assert_eq!(landed.len(), 1, "{results:?}");
    let [lost] = results
        .into_iter()
        .filter(Result::is_err)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    taken(lost, bolt);
    let x = editor.pin().unwrap().view(bolt).unwrap().x;
    assert!(x == 1 || x == 2);
}
